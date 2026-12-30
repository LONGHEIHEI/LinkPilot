package dns

import (
	"context"
	"encoding/binary"
	"errors"
	"fmt"
	"io"
	"net"
	"strconv"
	"strings"
	"sync"
	"time"
)

// WireResolveFunc resolves one wire query through Resolver.Resolve so every
// TUN-hijacked system DNS query shares policy, domain rules, cache and history.
type WireResolveFunc func(ctx context.Context, domain string, recordType RecordType) (Result, error)

// Listener is a loopback-only DNS wire server (UDP and TCP on the same port).
// It exists so sing-box hijacked DNS and route resolve lookups can be answered
// by the engine resolver instead of sing-box-selected upstreams.
type Listener struct {
	ctx     context.Context
	cancel  context.CancelFunc
	packet  net.PacketConn
	tcp     net.Listener
	address string
	resolve WireResolveFunc

	wg        sync.WaitGroup
	closeOnce sync.Once
	closeErr  error
}

func StartListener(parent context.Context, resolve WireResolveFunc) (*Listener, error) {
	if resolve == nil {
		return nil, fmt.Errorf("DNS listener resolve callback is required")
	}
	if parent == nil {
		parent = context.Background()
	}
	var packet net.PacketConn
	var tcp net.Listener
	var err error
	for attempt := 0; attempt < 16; attempt++ {
		packet, err = net.ListenPacket("udp4", "127.0.0.1:0")
		if err != nil {
			return nil, fmt.Errorf("listen DNS UDP loopback: %w", err)
		}
		udpAddress := packet.LocalAddr().(*net.UDPAddr)
		tcpAddress := net.JoinHostPort("127.0.0.1", strconv.Itoa(udpAddress.Port))
		tcp, err = net.Listen("tcp4", tcpAddress)
		if err == nil {
			break
		}
		_ = packet.Close()
		packet, tcp = nil, nil
	}
	if packet == nil || tcp == nil {
		return nil, fmt.Errorf("reserve matching loopback DNS UDP/TCP port: %w", err)
	}
	ctx, cancel := context.WithCancel(parent)
	listener := &Listener{
		ctx:     ctx,
		cancel:  cancel,
		packet:  packet,
		tcp:     tcp,
		address: tcp.Addr().String(),
		resolve: resolve,
	}
	listener.wg.Add(2)
	go listener.serveUDP()
	go listener.serveTCP()
	context.AfterFunc(ctx, func() { _ = listener.Close() })
	return listener, nil
}

func (l *Listener) Addr() string { return l.address }

func (l *Listener) Close() error {
	l.closeOnce.Do(func() {
		l.cancel()
		var failures []error
		if l.packet != nil {
			if err := l.packet.Close(); err != nil && !errors.Is(err, net.ErrClosed) {
				failures = append(failures, err)
			}
		}
		if l.tcp != nil {
			if err := l.tcp.Close(); err != nil && !errors.Is(err, net.ErrClosed) {
				failures = append(failures, err)
			}
		}
		l.closeErr = errors.Join(failures...)
	})
	return l.closeErr
}

func (l *Listener) serveUDP() {
	defer l.wg.Done()
	buffer := make([]byte, 4096)
	for {
		count, remote, err := l.packet.ReadFrom(buffer)
		if err != nil {
			if errors.Is(err, net.ErrClosed) || l.ctx.Err() != nil {
				return
			}
			continue
		}
		query := append([]byte(nil), buffer[:count]...)
		l.wg.Add(1)
		go func() {
			defer l.wg.Done()
			response := l.answer(l.ctx, query)
			if len(response) == 0 || remote == nil {
				return
			}
			_, _ = l.packet.WriteTo(response, remote)
		}()
	}
}

func (l *Listener) serveTCP() {
	defer l.wg.Done()
	for {
		connection, err := l.tcp.Accept()
		if err != nil {
			if errors.Is(err, net.ErrClosed) || l.ctx.Err() != nil {
				return
			}
			continue
		}
		l.wg.Add(1)
		go func() {
			defer l.wg.Done()
			l.serveTCPConnection(connection)
		}()
	}
}

func (l *Listener) serveTCPConnection(connection net.Conn) {
	defer connection.Close()
	for {
		_ = connection.SetReadDeadline(time.Now().Add(10 * time.Second))
		var length uint16
		if err := binary.Read(connection, binary.BigEndian, &length); err != nil {
			return
		}
		if length == 0 || int(length) > maxDNSMessageBytes {
			return
		}
		query := make([]byte, int(length))
		if _, err := io.ReadFull(connection, query); err != nil {
			return
		}
		response := l.answer(l.ctx, query)
		if len(response) == 0 {
			return
		}
		_ = connection.SetWriteDeadline(time.Now().Add(10 * time.Second))
		if err := binary.Write(connection, binary.BigEndian, uint16(len(response))); err != nil {
			return
		}
		if _, err := connection.Write(response); err != nil {
			return
		}
	}
}

func (l *Listener) answer(ctx context.Context, packet []byte) []byte {
	return answerWirePacket(ctx, packet, l.resolve)
}

// answerWirePacket resolves one raw DNS packet through the shared wire path.
// Both the UDP/TCP listener and local HTTPS DoH server call it so policy,
// rules, cache, history and HTTPS/SVCB/TXT passthrough stay identical.
func answerWirePacket(ctx context.Context, packet []byte, resolve WireResolveFunc) []byte {
	query, errCode, err := parseWireQuery(packet)
	if err != nil {
		if len(packet) < 12 || errCode < 0 {
			return nil
		}
		return buildWireResponse(binary.BigEndian.Uint16(packet[0:2]), binary.BigEndian.Uint16(packet[2:4]), errCode, nil, nil)
	}
	if errCode != 0 {
		return buildWireResponse(query.id, query.flags, errCode, query.question, nil)
	}
	result, resolveErr := resolve(ctx, query.domain, query.recordType)
	if resolveErr != nil {
		code := 2
		var responseErr responseCodeError
		if errors.As(resolveErr, &responseErr) {
			code = responseErr.Code
		}
		return buildWireResponse(query.id, query.flags, code, query.question, nil)
	}
	ttl := wireResponseTTL(result)
	records := wireResponseAnswers(result, query, ttl)
	return buildWireResponse(query.id, query.flags, 0, query.question, records)
}

type wireQuery struct {
	id         uint16
	flags      uint16
	domain     string
	recordType RecordType
	wireType   uint16
	question   []byte
}

// parseWireQuery validates a single-question UDP/TCP DNS query. A non-negative
// errCode asks the caller to reply with that RCODE; errCode < 0 means the packet
// must be dropped without a response.
func parseWireQuery(packet []byte) (wireQuery, int, error) {
	if len(packet) < 12 {
		return wireQuery{}, -1, fmt.Errorf("short DNS query")
	}
	id := binary.BigEndian.Uint16(packet[0:2])
	flags := binary.BigEndian.Uint16(packet[2:4])
	if flags&0x8000 != 0 {
		return wireQuery{}, -1, fmt.Errorf("DNS packet is not a query")
	}
	if flags&0x7800 != 0 {
		return wireQuery{id: id, flags: flags}, 4, nil
	}
	questionCount := int(binary.BigEndian.Uint16(packet[4:6]))
	if questionCount != 1 {
		return wireQuery{id: id, flags: flags}, 1, nil
	}
	name, offset, err := readWireName(packet, 12, 0)
	if err != nil || offset+4 > len(packet) {
		return wireQuery{id: id, flags: flags}, 1, nil
	}
	wireType := binary.BigEndian.Uint16(packet[offset : offset+2])
	class := binary.BigEndian.Uint16(packet[offset+2 : offset+4])
	question := append([]byte(nil), packet[12:offset+4]...)
	domain, err := normalizeDomain(name)
	if err != nil {
		return wireQuery{id: id, flags: flags}, 1, nil
	}
	if class != 1 {
		return wireQuery{id: id, flags: flags, question: question}, 4, nil
	}
	var recordType RecordType
	switch wireType {
	case dnsTypeA:
		recordType = RecordA
	case dnsTypeAAAA:
		recordType = RecordAAAA
	case dnsTypeTXT:
		recordType = RecordTXT
	case dnsTypeSVCB:
		recordType = RecordSVCB
	case dnsTypeHTTPS:
		recordType = RecordHTTPS
	default:
		return wireQuery{id: id, flags: flags, question: question}, 4, nil
	}
	return wireQuery{
		id:         id,
		flags:      flags,
		domain:     domain,
		recordType: recordType,
		wireType:   wireType,
		question:   question,
	}, 0, nil
}

func readWireName(packet []byte, offset int, depth int) (string, int, error) {
	if depth > 8 {
		return "", 0, fmt.Errorf("DNS compression pointer loop")
	}
	var labels []string
	next := -1
	for steps := 0; steps <= 128; steps++ {
		if offset >= len(packet) {
			return "", 0, fmt.Errorf("truncated DNS name")
		}
		length := int(packet[offset])
		switch {
		case length == 0:
			if next < 0 {
				next = offset + 1
			}
			return strings.Join(labels, "."), next, nil
		case length&0xc0 == 0xc0:
			if offset+1 >= len(packet) {
				return "", 0, fmt.Errorf("truncated DNS compression pointer")
			}
			pointer := (length&0x3f)<<8 | int(packet[offset+1])
			if pointer >= len(packet) {
				return "", 0, fmt.Errorf("invalid DNS compression pointer")
			}
			suffix, _, err := readWireName(packet, pointer, depth+1)
			if err != nil {
				return "", 0, err
			}
			if suffix != "" {
				labels = append(labels, suffix)
			}
			if next < 0 {
				next = offset + 2
			}
			return strings.Join(labels, "."), next, nil
		case length&0xc0 != 0 || length > 63:
			return "", 0, fmt.Errorf("invalid DNS label")
		default:
			offset++
			if offset+length > len(packet) {
				return "", 0, fmt.Errorf("truncated DNS label")
			}
			labels = append(labels, string(packet[offset:offset+length]))
			offset += length
		}
	}
	return "", 0, fmt.Errorf("too many DNS labels")
}

func wireAddresses(result Result, recordType RecordType) []string {
	candidates := append([]string(nil), result.Addresses...)
	if result.Address != "" && !contains(candidates, result.Address) {
		candidates = append([]string{result.Address}, candidates...)
	}
	var addresses []string
	seen := map[string]bool{}
	for _, value := range candidates {
		ip := net.ParseIP(value)
		if ip == nil {
			continue
		}
		if recordType == RecordA {
			ipv4 := ip.To4()
			if ipv4 == nil || isFakeIPv4(ipv4) {
				continue
			}
			value = ipv4.String()
		} else {
			if ip.To4() != nil {
				continue
			}
			value = ip.String()
		}
		if !seen[value] {
			seen[value] = true
			addresses = append(addresses, value)
		}
	}
	return addresses
}

func wireResponseTTL(result Result) uint32 {
	ttl := uint32(60)
	if result.ExpiresAt != nil {
		if remaining := time.Until(*result.ExpiresAt); remaining > time.Second {
			ttl = uint32(remaining / time.Second)
			if ttl > 3600 {
				ttl = 3600
			}
		}
	}
	return ttl
}

type wireResponseAnswer struct {
	Name []byte
	Type uint16
	TTL  uint32
	Data []byte
}

func wireResponseAnswers(result Result, query wireQuery, fallbackTTL uint32) []wireResponseAnswer {
	if isRawRecordType(query.wireType) {
		answers := make([]wireResponseAnswer, 0, len(result.rawRecords))
		for _, record := range result.rawRecords {
			if record.Type != query.wireType {
				continue
			}
			answers = append(answers, wireResponseAnswer{
				Name: append([]byte(nil), record.Name...),
				Type: record.Type,
				TTL:  rawResponseTTL(record.TTL, fallbackTTL),
				Data: append([]byte(nil), record.Data...),
			})
		}
		return answers
	}
	addresses := wireAddresses(result, query.recordType)
	answers := make([]wireResponseAnswer, 0, len(addresses))
	for _, value := range addresses {
		ip := net.ParseIP(value)
		if ip == nil {
			continue
		}
		var data []byte
		if query.wireType == dnsTypeA {
			ipv4 := ip.To4()
			if ipv4 == nil {
				continue
			}
			data = []byte(ipv4)
		} else {
			if ip.To4() != nil {
				continue
			}
			data = []byte(ip.To16())
		}
		answers = append(answers, wireResponseAnswer{Type: query.wireType, TTL: fallbackTTL, Data: data})
	}
	return answers
}

func rawResponseTTL(ttl time.Duration, fallback uint32) uint32 {
	if ttl <= 0 {
		return fallback
	}
	seconds := uint32(ttl / time.Second)
	if seconds == 0 {
		seconds = 1
	}
	if seconds > 3600 {
		seconds = 3600
	}
	if fallback > 0 && fallback < seconds {
		seconds = fallback
	}
	return seconds
}

func buildWireResponse(id uint16, requestFlags uint16, rcode int, question []byte, records []wireResponseAnswer) []byte {
	flags := uint16(0x8000) | (requestFlags & 0x0100) | 0x0080 | uint16(rcode&0x0f)
	questionCount := 0
	if len(question) > 0 {
		questionCount = 1
	}
	var answers []byte
	answerCount := 0
	if rcode == 0 {
		for _, record := range records {
			if len(record.Data) > 0xffff {
				continue
			}
			if len(record.Name) == 0 {
				answers = append(answers, 0xc0, 0x0c)
			} else {
				answers = append(answers, record.Name...)
			}
			answers = binary.BigEndian.AppendUint16(answers, record.Type)
			answers = binary.BigEndian.AppendUint16(answers, 1)
			answers = binary.BigEndian.AppendUint32(answers, record.TTL)
			answers = binary.BigEndian.AppendUint16(answers, uint16(len(record.Data)))
			answers = append(answers, record.Data...)
			answerCount++
		}
	}
	response := make([]byte, 12, 12+len(question)+len(answers))
	binary.BigEndian.PutUint16(response[0:2], id)
	binary.BigEndian.PutUint16(response[2:4], flags)
	binary.BigEndian.PutUint16(response[4:6], uint16(questionCount))
	binary.BigEndian.PutUint16(response[6:8], uint16(answerCount))
	response = append(response, question...)
	response = append(response, answers...)
	return response
}
