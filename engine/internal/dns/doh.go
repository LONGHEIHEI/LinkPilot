package dns

import (
	"context"
	"crypto/tls"
	"encoding/base64"
	"errors"
	"fmt"
	"io"
	"log"
	"mime"
	"net"
	"net/http"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"
)

const (
	// DefaultDoHPath is the RFC 8484 query endpoint served on loopback.
	DefaultDoHPath = "/dns-query"
	// DefaultDoHListenHost pins the local DoH listener to IPv4 loopback so it
	// can never be reached from other hosts.
	DefaultDoHListenHost = "127.0.0.1"

	doHMaxConcurrentRequests = 64
	doHRequestTimeout        = 10 * time.Second
	doHShutdownGrace         = 2 * time.Second
)

// DoHConfig configures LinkPilot's loopback HTTPS DNS-over-HTTPS listener.
// The listener always reuses the running engine resolver (policy, rules,
// rewrites, hosts, cache and HTTPS/SVCB/TXT passthrough).
type DoHConfig struct {
	ListenHost string `json:"listen_host,omitempty"`
	Port       int    `json:"port"`
	Path       string `json:"path,omitempty"`
	CertFile   string `json:"cert_file"`
	KeyFile    string `json:"key_file"`
}

// NormalizeDoHConfig validates and fills defaults for a local DoH listener.
func NormalizeDoHConfig(config DoHConfig) (DoHConfig, error) {
	config.ListenHost = strings.TrimSpace(config.ListenHost)
	if config.ListenHost == "" {
		config.ListenHost = DefaultDoHListenHost
	}
	ip := net.ParseIP(config.ListenHost)
	if ip == nil || ip.To4() == nil || !ip.IsLoopback() || config.ListenHost != DefaultDoHListenHost {
		return DoHConfig{}, fmt.Errorf("local DoH listen_host must be %s", DefaultDoHListenHost)
	}
	if config.Port < 0 || config.Port > 65535 {
		return DoHConfig{}, fmt.Errorf("invalid local DoH port %d", config.Port)
	}
	config.Path = strings.TrimSpace(config.Path)
	if config.Path == "" {
		config.Path = DefaultDoHPath
	}
	if config.Path != DefaultDoHPath {
		return DoHConfig{}, fmt.Errorf("local DoH path must be %s", DefaultDoHPath)
	}
	config.CertFile = strings.TrimSpace(config.CertFile)
	config.KeyFile = strings.TrimSpace(config.KeyFile)
	if config.CertFile == "" || config.KeyFile == "" {
		return DoHConfig{}, fmt.Errorf("local DoH cert_file and key_file are required")
	}
	return config, nil
}

// DoHServer is a loopback-only HTTPS DNS-over-HTTPS server.
type DoHServer struct {
	ctx       context.Context
	cancel    context.CancelFunc
	listener  net.Listener
	server    *http.Server
	url       string
	address   string
	path      string
	resolve   WireResolveFunc
	semaphore chan struct{}
	cert      atomic.Pointer[tls.Certificate]

	wg        sync.WaitGroup
	closeOnce sync.Once
	closeErr  error
	serveMu   sync.Mutex
	serveErr  error
}

// StartDoH starts an HTTPS DoH listener on loopback using the shared wire
// resolver. Port 0 allocates an ephemeral port reported by URL().
func StartDoH(parent context.Context, config DoHConfig, resolve WireResolveFunc) (*DoHServer, error) {
	if resolve == nil {
		return nil, fmt.Errorf("local DoH resolve callback is required")
	}
	normalized, err := NormalizeDoHConfig(config)
	if err != nil {
		return nil, err
	}
	certificate, err := tls.LoadX509KeyPair(normalized.CertFile, normalized.KeyFile)
	if err != nil {
		return nil, fmt.Errorf("load local DoH certificate: %w", err)
	}
	if parent == nil {
		parent = context.Background()
	}
	listener, err := net.Listen("tcp4", net.JoinHostPort(normalized.ListenHost, strconv.Itoa(normalized.Port)))
	if err != nil {
		return nil, fmt.Errorf("listen local DoH loopback: %w", err)
	}
	ctx, cancel := context.WithCancel(parent)
	server := &DoHServer{
		ctx:       ctx,
		cancel:    cancel,
		path:      normalized.Path,
		resolve:   resolve,
		semaphore: make(chan struct{}, doHMaxConcurrentRequests),
	}
	server.cert.Store(&certificate)
	tlsConfig := &tls.Config{
		MinVersion: tls.VersionTLS12,
		NextProtos: []string{"http/1.1"},
		GetCertificate: func(*tls.ClientHelloInfo) (*tls.Certificate, error) {
			current := server.cert.Load()
			if current == nil {
				return nil, errors.New("local DoH certificate is unavailable")
			}
			return current, nil
		},
	}
	tlsListener := tls.NewListener(listener, tlsConfig)
	address := listener.Addr().String()
	server.listener = tlsListener
	server.url = "https://" + address + normalized.Path
	server.address = address
	server.server = &http.Server{
		Handler:           server,
		ReadHeaderTimeout: 5 * time.Second,
		ReadTimeout:       doHRequestTimeout,
		WriteTimeout:      doHRequestTimeout,
		IdleTimeout:       30 * time.Second,
		MaxHeaderBytes:    16 * 1024,
		ErrorLog:          log.New(io.Discard, "", 0),
	}
	server.wg.Add(1)
	go func() {
		defer server.wg.Done()
		serveErr := server.server.Serve(tlsListener)
		server.serveMu.Lock()
		if serveErr != nil && !errors.Is(serveErr, http.ErrServerClosed) && !errors.Is(serveErr, net.ErrClosed) {
			server.serveErr = serveErr
		}
		server.serveMu.Unlock()
	}()
	context.AfterFunc(ctx, func() { _ = server.Close() })
	return server, nil
}

// Addr returns the bound loopback host:port.
func (s *DoHServer) Addr() string { return s.address }

// URL returns the full HTTPS endpoint URL including the query path.
func (s *DoHServer) URL() string { return s.url }

// ReloadCertificate atomically swaps the TLS certificate used for new
// handshakes without closing the listener or interrupting in-flight requests.
func (s *DoHServer) ReloadCertificate(certFile, keyFile string) error {
	certFile = strings.TrimSpace(certFile)
	keyFile = strings.TrimSpace(keyFile)
	if certFile == "" || keyFile == "" {
		return fmt.Errorf("local DoH cert_file and key_file are required")
	}
	if s.ctx != nil && s.ctx.Err() != nil {
		return fmt.Errorf("local DoH server is closed")
	}
	certificate, err := tls.LoadX509KeyPair(certFile, keyFile)
	if err != nil {
		return fmt.Errorf("load local DoH certificate: %w", err)
	}
	s.cert.Store(&certificate)
	return nil
}

// Close stops accepting requests, cancels in-flight resolutions and releases
// the loopback port.
func (s *DoHServer) Close() error {
	s.closeOnce.Do(func() {
		s.cancel()
		closeErr := s.server.Close()
		if errors.Is(closeErr, http.ErrServerClosed) || errors.Is(closeErr, net.ErrClosed) {
			closeErr = nil
		}
		done := make(chan struct{})
		go func() {
			s.wg.Wait()
			close(done)
		}()
		var waitErr error
		select {
		case <-done:
		case <-time.After(doHShutdownGrace):
			waitErr = fmt.Errorf("local DoH shutdown timed out")
		}
		s.serveMu.Lock()
		serveErr := s.serveErr
		s.serveErr = nil
		s.serveMu.Unlock()
		s.closeErr = errors.Join(closeErr, waitErr, serveErr)
	})
	return s.closeErr
}

func (s *DoHServer) ServeHTTP(writer http.ResponseWriter, request *http.Request) {
	if request.URL.Path != s.path {
		http.NotFound(writer, request)
		return
	}
	switch request.Method {
	case http.MethodPost:
		if !isDNSMessageContentType(request.Header.Get("Content-Type")) {
			http.Error(writer, "content-type must be application/dns-message", http.StatusUnsupportedMediaType)
			return
		}
	case http.MethodGet:
	default:
		writer.Header().Set("Allow", "GET, POST")
		http.Error(writer, "method not allowed", http.StatusMethodNotAllowed)
		return
	}
	select {
	case s.semaphore <- struct{}{}:
		defer func() { <-s.semaphore }()
	default:
		http.Error(writer, "too many concurrent DNS requests", http.StatusServiceUnavailable)
		return
	}

	ctx, cancel := context.WithTimeout(request.Context(), doHRequestTimeout)
	defer cancel()
	stop := context.AfterFunc(s.ctx, cancel)
	defer stop()

	packet, status, err := readDoHQuery(writer, request)
	if err != nil {
		http.Error(writer, err.Error(), status)
		return
	}
	response := answerWirePacket(ctx, packet, s.resolve)
	if len(response) == 0 {
		http.Error(writer, "invalid DNS query", http.StatusBadRequest)
		return
	}
	writer.Header().Set("Content-Type", "application/dns-message")
	writer.Header().Set("X-Content-Type-Options", "nosniff")
	writer.WriteHeader(http.StatusOK)
	_, _ = writer.Write(response)
}

func isDNSMessageContentType(value string) bool {
	if strings.TrimSpace(value) == "" {
		return false
	}
	mediaType, _, err := mime.ParseMediaType(value)
	if err != nil {
		return false
	}
	return strings.EqualFold(mediaType, "application/dns-message")
}

func readDoHQuery(writer http.ResponseWriter, request *http.Request) ([]byte, int, error) {
	if request.Method == http.MethodGet {
		encoded := request.URL.Query().Get("dns")
		if encoded == "" {
			return nil, http.StatusBadRequest, fmt.Errorf("missing dns query parameter")
		}
		if len(encoded) > base64.RawURLEncoding.EncodedLen(maxDNSMessageBytes) {
			return nil, http.StatusRequestEntityTooLarge, fmt.Errorf("DNS query exceeds %d bytes", maxDNSMessageBytes)
		}
		packet, err := base64.RawURLEncoding.DecodeString(encoded)
		if err != nil {
			packet, err = base64.URLEncoding.DecodeString(encoded)
		}
		if err != nil {
			return nil, http.StatusBadRequest, fmt.Errorf("invalid base64url DNS query")
		}
		if len(packet) == 0 || len(packet) > maxDNSMessageBytes {
			return nil, http.StatusBadRequest, fmt.Errorf("invalid DNS query size")
		}
		return packet, 0, nil
	}

	body := http.MaxBytesReader(writer, request.Body, maxDNSMessageBytes)
	packet, err := io.ReadAll(body)
	if err != nil {
		var tooLarge *http.MaxBytesError
		if errors.As(err, &tooLarge) {
			return nil, http.StatusRequestEntityTooLarge, fmt.Errorf("DNS query exceeds %d bytes", maxDNSMessageBytes)
		}
		return nil, http.StatusBadRequest, fmt.Errorf("read DNS query body")
	}
	if len(packet) == 0 {
		return nil, http.StatusBadRequest, fmt.Errorf("empty DNS query")
	}
	return packet, 0, nil
}
