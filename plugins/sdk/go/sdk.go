// Package pluginsdk implements the plugin side of the LinkPilot JSONL plugin
// protocol (linkpilot-plugin-v1). Plugins are standalone executables that
// exchange newline-delimited JSON-RPC 2.0 messages on stdin/stdout and use
// stderr for diagnostics.
package pluginsdk

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"strings"
	"sync"
	"time"
)

const (
	protocolVersion = "linkpilot-plugin-v1"
	maxLineBytes    = 1 << 20
	hostCallTimeout = 5 * time.Second
)

// PluginInfo describes the plugin identity and granted permissions.
type PluginInfo struct {
	ID          string   `json:"id"`
	Version     string   `json:"version"`
	Permissions []string `json:"permissions"`
}

// InitializeParams is sent by the host in plugin.initialize.
type InitializeParams struct {
	Protocol    string         `json:"protocol"`
	HostAPI     string         `json:"host_api"`
	Plugin      PluginInfo     `json:"plugin"`
	Config      map[string]any `json:"config"`
	HostMethods []string       `json:"host_methods"`
}

// HookParams is sent for each hook invocation.
type HookParams struct {
	Config  map[string]any  `json:"config"`
	Context json.RawMessage `json:"context,omitempty"`
}

// Plugin is implemented by plugin authors. Initialize and Shutdown run once per
// process lifetime; Handle is called for declared hooks.
type Plugin interface {
	Initialize(ctx context.Context, host *HostClient, params InitializeParams) error
	Handle(ctx context.Context, hook string, params HookParams) (any, error)
	Shutdown(ctx context.Context) error
}

// HandlerFuncs is an optional adapter for small plugins.
type HandlerFuncs struct {
	InitializeFunc func(ctx context.Context, host *HostClient, params InitializeParams) error
	HandleFunc     func(ctx context.Context, hook string, params HookParams) (any, error)
	ShutdownFunc   func(ctx context.Context) error
}

// Initialize implements Plugin.
func (h HandlerFuncs) Initialize(ctx context.Context, host *HostClient, params InitializeParams) error {
	if h.InitializeFunc != nil {
		return h.InitializeFunc(ctx, host, params)
	}
	return nil
}

// Handle implements Plugin.
func (h HandlerFuncs) Handle(ctx context.Context, hook string, params HookParams) (any, error) {
	if h.HandleFunc == nil {
		return nil, fmt.Errorf("未实现的钩子：%s", hook)
	}
	return h.HandleFunc(ctx, hook, params)
}

// Shutdown implements Plugin.
func (h HandlerFuncs) Shutdown(ctx context.Context) error {
	if h.ShutdownFunc != nil {
		return h.ShutdownFunc(ctx)
	}
	return nil
}

type rpcError struct {
	Code    int    `json:"code"`
	Message string `json:"message"`
}

type incomingMessage struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id"`
	Method  string          `json:"method"`
	Params  json.RawMessage `json:"params"`
	Result  json.RawMessage `json:"result"`
	Error   *rpcError       `json:"error"`
}

type outgoingMessage struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id,omitempty"`
	Method  string          `json:"method,omitempty"`
	Params  any             `json:"params,omitempty"`
	Result  any             `json:"result,omitempty"`
	Error   *rpcError       `json:"error,omitempty"`
}

// HostClient lets handlers call the host. It is safe for concurrent use.
type HostClient struct {
	server *server
}

// Log writes a message to the host-managed plugin log. level is one of debug,
// info, warn or error.
func (h *HostClient) Log(ctx context.Context, level, message string) error {
	if h == nil || h.server == nil {
		return errors.New("宿主客户端不可用")
	}
	_, err := h.server.callHost(ctx, "host/log", map[string]any{"level": level, "message": message})
	return err
}

// StorageGet reads a JSON value from the plugin's private storage namespace.
// It returns json.RawMessage("null") when the key does not exist. Requires the
// "storage" permission in plugin.json.
func (h *HostClient) StorageGet(ctx context.Context, key string) (json.RawMessage, error) {
	if h == nil || h.server == nil {
		return nil, errors.New("宿主客户端不可用")
	}
	result, err := h.server.callHost(ctx, "host/storage.get", map[string]any{"key": key})
	if err != nil {
		return nil, err
	}
	var payload struct {
		Value json.RawMessage `json:"value"`
	}
	if err := json.Unmarshal(result, &payload); err != nil {
		return nil, fmt.Errorf("解析宿主存储响应失败：%w", err)
	}
	if len(payload.Value) == 0 {
		return json.RawMessage("null"), nil
	}
	return payload.Value, nil
}

// StorageSet persists a JSON value under key. Requires the "storage"
// permission in plugin.json.
func (h *HostClient) StorageSet(ctx context.Context, key string, value any) error {
	if h == nil || h.server == nil {
		return errors.New("宿主客户端不可用")
	}
	_, err := h.server.callHost(ctx, "host/storage.set", map[string]any{"key": key, "value": value})
	return err
}

type hostCallResult struct {
	result json.RawMessage
	err    *rpcError
}

type server struct {
	plugin Plugin

	writeMu sync.Mutex
	writer  io.Writer

	pendingMu sync.Mutex
	pending   map[string]chan hostCallResult
	nextID    uint64

	done chan struct{}
	once sync.Once
}

// Serve runs the plugin protocol until plugin.shutdown is received or stdin
// reaches EOF. Write diagnostics to stderr, never stdout.
func Serve(plugin Plugin) error {
	if plugin == nil {
		return errors.New("插件处理器不能为空")
	}
	s := &server{
		plugin:  plugin,
		writer:  os.Stdout,
		pending: map[string]chan hostCallResult{},
		done:    make(chan struct{}),
	}
	readErr := make(chan error, 1)
	go func() {
		readErr <- s.readLoop(os.Stdin)
	}()
	select {
	case err := <-readErr:
		if err != nil && !errors.Is(err, io.EOF) {
			return err
		}
		return nil
	case <-s.done:
		return nil
	}
}

func (s *server) shutdown() {
	s.once.Do(func() {
		close(s.done)
		s.pendingMu.Lock()
		pending := s.pending
		s.pending = map[string]chan hostCallResult{}
		s.pendingMu.Unlock()
		for _, waiter := range pending {
			select {
			case waiter <- hostCallResult{err: &rpcError{Code: -32000, Message: "插件正在关闭"}}:
			default:
			}
		}
	})
}

func (s *server) write(message outgoingMessage) error {
	payload, err := json.Marshal(message)
	if err != nil {
		return err
	}
	payload = append(payload, '\n')
	s.writeMu.Lock()
	defer s.writeMu.Unlock()
	_, err = s.writer.Write(payload)
	return err
}

func (s *server) callHost(ctx context.Context, method string, params any) (json.RawMessage, error) {
	s.pendingMu.Lock()
	s.nextID++
	id := s.nextID
	key := fmt.Sprintf(`"sdk-%d"`, id)
	waiter := make(chan hostCallResult, 1)
	s.pending[key] = waiter
	s.pendingMu.Unlock()

	rawID, _ := json.Marshal(fmt.Sprintf("sdk-%d", id))
	if err := s.write(outgoingMessage{JSONRPC: "2.0", ID: rawID, Method: method, Params: params}); err != nil {
		s.removePending(key)
		return nil, err
	}
	if _, hasDeadline := ctx.Deadline(); !hasDeadline {
		var cancel context.CancelFunc
		ctx, cancel = context.WithTimeout(ctx, hostCallTimeout)
		defer cancel()
	}
	select {
	case response := <-waiter:
		if response.err != nil {
			return nil, errors.New(response.err.Message)
		}
		return response.result, nil
	case <-ctx.Done():
		s.removePending(key)
		return nil, ctx.Err()
	case <-s.done:
		return nil, errors.New("插件正在关闭")
	}
}

func (s *server) removePending(key string) {
	s.pendingMu.Lock()
	delete(s.pending, key)
	s.pendingMu.Unlock()
}

func (s *server) readLoop(reader io.Reader) error {
	buffered := bufio.NewReaderSize(reader, 64<<10)
	for {
		line, err := readBoundedLine(buffered, maxLineBytes)
		if len(bytes.TrimSpace(line)) > 0 {
			s.handleLine(line)
		}
		if err != nil {
			if errors.Is(err, io.EOF) {
				s.shutdown()
				return io.EOF
			}
			if errors.Is(err, errLineTooLong) {
				return errors.New("输入消息超过 1 MiB 限制")
			}
			return err
		}
	}
}

var errLineTooLong = errors.New("line too long")

func readBoundedLine(reader *bufio.Reader, limit int) ([]byte, error) {
	var buffer []byte
	eof := false
	for {
		fragment, err := reader.ReadSlice('\n')
		if len(buffer)+len(fragment) > limit+1 {
			return nil, errLineTooLong
		}
		buffer = append(buffer, fragment...)
		if err == nil {
			break
		}
		if errors.Is(err, bufio.ErrBufferFull) {
			continue
		}
		if errors.Is(err, io.EOF) {
			eof = true
			break
		}
		return nil, err
	}
	buffer = bytes.TrimRight(buffer, "\r\n")
	if len(buffer) > limit {
		return nil, errLineTooLong
	}
	if eof {
		return buffer, io.EOF
	}
	return buffer, nil
}

func (s *server) handleLine(line []byte) {
	trimmed := bytes.TrimSpace(line)
	var object map[string]json.RawMessage
	if err := json.Unmarshal(trimmed, &object); err != nil || object == nil {
		fmt.Fprintln(os.Stderr, "linkpilot-plugin-sdk: 忽略无效 JSON 行")
		return
	}
	message := incomingMessage{
		ID:     object["id"],
		Result: object["result"],
	}
	if raw, ok := object["jsonrpc"]; ok {
		_ = json.Unmarshal(raw, &message.JSONRPC)
	}
	if raw, ok := object["method"]; ok {
		_ = json.Unmarshal(raw, &message.Method)
	}
	if raw, ok := object["params"]; ok {
		message.Params = raw
	}
	if raw, ok := object["error"]; ok && string(bytes.TrimSpace(raw)) != "null" {
		var rpcErr rpcError
		if json.Unmarshal(raw, &rpcErr) == nil {
			message.Error = &rpcErr
		}
	}
	if message.Method != "" {
		if message.Method != "plugin.shutdown" {
			go s.handleRequest(message)
		} else {
			go s.handleShutdown(message)
		}
		return
	}
	key := strings.TrimSpace(string(message.ID))
	s.pendingMu.Lock()
	waiter, exists := s.pending[key]
	if exists {
		delete(s.pending, key)
	}
	s.pendingMu.Unlock()
	if !exists {
		return
	}
	select {
	case waiter <- hostCallResult{result: message.Result, err: message.Error}:
	default:
	}
}

func (s *server) handleRequest(message incomingMessage) {
	response := outgoingMessage{JSONRPC: "2.0", ID: message.ID}
	var result any
	var rpcErr *rpcError
	ctx := context.Background()
	switch message.Method {
	case "plugin.initialize":
		var params InitializeParams
		if err := decodeParams(message.Params, &params); err != nil {
			rpcErr = &rpcError{Code: -32602, Message: "初始化参数无效：" + err.Error()}
		} else if params.Protocol != protocolVersion {
			rpcErr = &rpcError{Code: -32000, Message: "不支持的插件协议：" + params.Protocol}
		} else if err := s.plugin.Initialize(ctx, &HostClient{server: s}, params); err != nil {
			rpcErr = &rpcError{Code: -32000, Message: err.Error()}
		} else {
			result = map[string]any{}
		}
	case "plugin.shutdown":
		result = map[string]any{}
	default:
		hook := strings.TrimPrefix(message.Method, "hooks/")
		if !strings.HasPrefix(message.Method, "hooks/") {
			rpcErr = &rpcError{Code: -32601, Message: "未找到方法：" + message.Method}
		} else {
			var params HookParams
			if err := decodeParams(message.Params, &params); err != nil {
				rpcErr = &rpcError{Code: -32602, Message: "钩子参数无效：" + err.Error()}
			} else if output, err := s.plugin.Handle(ctx, hook, params); err != nil {
				rpcErr = &rpcError{Code: -32000, Message: err.Error()}
			} else {
				result = output
			}
		}
	}
	if rpcErr != nil {
		response.Error = rpcErr
	} else {
		if result == nil {
			result = map[string]any{}
		}
		response.Result = result
	}
	if err := s.write(response); err != nil {
		fmt.Fprintln(os.Stderr, "linkpilot-plugin-sdk:", err)
	}
}

func (s *server) handleShutdown(message incomingMessage) {
	ctx, cancel := context.WithTimeout(context.Background(), 2*time.Second)
	defer cancel()
	response := outgoingMessage{JSONRPC: "2.0", ID: message.ID, Result: map[string]any{}}
	if err := s.plugin.Shutdown(ctx); err != nil {
		response.Result = nil
		response.Error = &rpcError{Code: -32000, Message: err.Error()}
	}
	_ = s.write(response)
	s.shutdown()
}

func decodeParams(raw json.RawMessage, target any) error {
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 || string(trimmed) == "null" {
		trimmed = []byte("{}")
	}
	decoder := json.NewDecoder(bytes.NewReader(trimmed))
	if err := decoder.Decode(target); err != nil {
		return err
	}
	return nil
}

// MustServe runs Serve and exits with status 1 on protocol errors.
func MustServe(plugin Plugin) {
	if err := Serve(plugin); err != nil {
		fmt.Fprintln(os.Stderr, "linkpilot-plugin-sdk:", err)
		os.Exit(1)
	}
}
