package plugins

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strconv"
	"strings"
	"sync"
	"sync/atomic"
	"time"
	"unicode/utf8"
)

const (
	maxPluginMessageBytes = 1 << 20
	initializeTimeout     = 10 * time.Second
	shutdownTimeout       = 2 * time.Second
	stopWaitTimeout       = 3 * time.Second
	writeTimeout          = 2 * time.Second
)

// processTree contains a plugin process together with any descendants it
// spawns. terminate kills the whole tree; close releases platform containers
// (Windows Job Object handle or Unix process group) after the process exits.
type processTree interface {
	configure(cmd *exec.Cmd)
	attach(cmd *exec.Cmd) error
	terminate()
	close()
}

var (
	errLineTooLong = errors.New("插件输出单行超过 1 MiB 限制")
	logKeyPattern  = regexp.MustCompile(`^[A-Za-z0-9._-]{1,128}$`)
)

type rpcError struct {
	Code    int    `json:"code"`
	Message string `json:"message"`
	Data    any    `json:"data,omitempty"`
}

func (e *rpcError) Error() string {
	if e == nil {
		return ""
	}
	return fmt.Sprintf("%s (code %d)", e.Message, e.Code)
}

type rpcRequest struct {
	JSONRPC string `json:"jsonrpc"`
	ID      uint64 `json:"id,omitempty"`
	Method  string `json:"method"`
	Params  any    `json:"params,omitempty"`
}

type rpcResponse struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id"`
	Result  any             `json:"result,omitempty"`
	Error   *rpcError       `json:"error,omitempty"`
}

type callResult struct {
	result json.RawMessage
	err    *rpcError
	trans  error
}

type pluginProcess struct {
	rt      *pluginRuntime
	cmd     *exec.Cmd
	tree    processTree
	stdin   io.WriteCloser
	stdout  io.ReadCloser
	writeCh chan []byte
	done    chan struct{}

	exited   atomic.Bool
	killed   atomic.Bool
	intended atomic.Bool

	pendingMu sync.Mutex
	pending   map[string]chan callResult
	nextID    uint64

	reasonMu sync.Mutex
	reason   error
	exitErr  error
}

func (p *pluginProcess) setReason(err error) {
	if err == nil {
		return
	}
	p.reasonMu.Lock()
	if p.reason == nil {
		p.reason = err
	}
	p.reasonMu.Unlock()
}

func (p *pluginProcess) failure() error {
	p.reasonMu.Lock()
	defer p.reasonMu.Unlock()
	if p.reason != nil {
		return p.reason
	}
	if p.exitErr != nil {
		return p.exitErr
	}
	return nil
}

func (p *pluginProcess) isAlive() bool {
	select {
	case <-p.done:
		return false
	default:
		return true
	}
}

func (p *pluginProcess) kill() {
	if p.killed.CompareAndSwap(false, true) {
		if p.tree != nil {
			p.tree.terminate()
		}
		if p.cmd != nil && p.cmd.Process != nil {
			_ = p.cmd.Process.Kill()
		}
	}
}

func (p *pluginProcess) send(ctx context.Context, payload []byte) error {
	select {
	case p.writeCh <- payload:
		return nil
	case <-p.done:
		return p.closedError()
	case <-ctx.Done():
		return ctx.Err()
	}
}

func (p *pluginProcess) closedError() error {
	if err := p.failure(); err != nil {
		return err
	}
	return errors.New("插件进程已退出")
}

func (p *pluginProcess) call(ctx context.Context, method string, params any) (json.RawMessage, *rpcError, error) {
	p.pendingMu.Lock()
	p.nextID++
	id := p.nextID
	key := strconv.FormatUint(id, 10)
	waiter := make(chan callResult, 1)
	p.pending[key] = waiter
	p.pendingMu.Unlock()

	payload, err := json.Marshal(rpcRequest{JSONRPC: "2.0", ID: id, Method: method, Params: params})
	if err != nil {
		p.removePending(key)
		return nil, nil, fmt.Errorf("编码插件请求失败：%w", err)
	}
	if err := p.send(ctx, append(payload, '\n')); err != nil {
		p.removePending(key)
		if errors.Is(err, context.DeadlineExceeded) || errors.Is(err, context.Canceled) {
			return nil, nil, err
		}
		return nil, nil, p.closedError()
	}
	select {
	case response := <-waiter:
		return response.result, response.err, response.trans
	case <-ctx.Done():
		p.removePending(key)
		return nil, nil, ctx.Err()
	case <-p.done:
		p.removePending(key)
		return nil, nil, p.closedError()
	}
}

func (p *pluginProcess) removePending(key string) {
	p.pendingMu.Lock()
	delete(p.pending, key)
	p.pendingMu.Unlock()
}

func (p *pluginProcess) settlePending(key string, outcome callResult) {
	p.pendingMu.Lock()
	waiter, ok := p.pending[key]
	if ok {
		delete(p.pending, key)
	}
	p.pendingMu.Unlock()
	if ok {
		select {
		case waiter <- outcome:
		default:
		}
	}
}

func (p *pluginProcess) failPending(err error) {
	p.pendingMu.Lock()
	pending := p.pending
	p.pending = map[string]chan callResult{}
	p.pendingMu.Unlock()
	for _, waiter := range pending {
		select {
		case waiter <- callResult{trans: err}:
		default:
		}
	}
}

func (p *pluginProcess) writeRaw(payload []byte) bool {
	ctx, cancel := context.WithTimeout(context.Background(), writeTimeout)
	defer cancel()
	return p.send(ctx, payload) == nil
}

func (p *pluginProcess) writerLoop() {
	for {
		select {
		case payload := <-p.writeCh:
			if _, err := p.stdin.Write(payload); err != nil {
				p.setReason(fmt.Errorf("写入插件标准输入失败：%w", err))
				return
			}
		case <-p.done:
			return
		}
	}
}

func (p *pluginProcess) run() {
	readErr := p.readLoop()
	if readErr != nil && !errors.Is(readErr, io.EOF) {
		p.setReason(readErr)
	}
	if !p.exited.Load() {
		// A protocol violation or a plugin that closed stdout without exiting
		// is terminated so no zombie process keeps running.
		p.kill()
	}
	waitErr := p.cmd.Wait()
	if p.tree != nil {
		// Closing the containment kills any descendant that outlived the
		// plugin process (Job Object KILL_ON_JOB_CLOSE / process group kill).
		p.tree.close()
	}
	p.reasonMu.Lock()
	p.exitErr = waitErr
	p.reasonMu.Unlock()
	p.exited.Store(true)
	_ = p.stdin.Close()
	failure := p.failure()
	message := "插件进程已退出"
	if failure != nil {
		message += "：" + failure.Error()
	}
	// Update the runtime snapshot before waking waiters so a call that returns
	// after a crash never observes a stale "running" status.
	p.rt.processExited(p, failure)
	p.failPending(errors.New(message))
	close(p.done)
}

func (p *pluginProcess) readLoop() error {
	reader := bufio.NewReaderSize(p.stdout, 64<<10)
	for {
		line, err := readBoundedLine(reader, maxPluginMessageBytes)
		if err != nil {
			if errors.Is(err, io.EOF) && len(line) > 0 {
				// A final line without trailing newline is still a complete JSON value.
			} else if errors.Is(err, io.EOF) {
				return io.EOF
			} else {
				return err
			}
		}
		if len(bytes.TrimSpace(line)) == 0 {
			if errors.Is(err, io.EOF) {
				return io.EOF
			}
			continue
		}
		if err := p.handleLine(line); err != nil {
			return err
		}
		if errors.Is(err, io.EOF) {
			return io.EOF
		}
	}
}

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

func (p *pluginProcess) handleLine(line []byte) error {
	// Any protocol traffic (hook responses, host reverse calls, notifications)
	// counts as plugin activity and restarts the idle countdown. The activity
	// scope also prevents idle stop while a reverse request is being handled.
	p.rt.beginProtocolActivity()
	defer p.rt.endProtocolActivity()
	var object map[string]json.RawMessage
	if err := json.Unmarshal(line, &object); err != nil || object == nil {
		return fmt.Errorf("插件协议错误：输出不是有效的 JSON 对象")
	}
	rawVersion, hasVersion := object["jsonrpc"]
	if !hasVersion || string(bytes.TrimSpace(rawVersion)) != `"2.0"` {
		return errors.New("插件协议错误：jsonrpc 必须为 \"2.0\"")
	}
	var method string
	rawMethod, hasMethod := object["method"]
	if hasMethod {
		if err := json.Unmarshal(rawMethod, &method); err != nil || method == "" {
			return errors.New("插件协议错误：method 必须是非空字符串")
		}
	}
	rawID, hasID := object["id"]
	idPresent := hasID && len(bytes.TrimSpace(rawID)) > 0 && string(bytes.TrimSpace(rawID)) != "null"
	if hasMethod {
		params := object["params"]
		if !idPresent {
			// Notifications are allowed but not part of the v1 host API; log them.
			p.rt.manager.appendLog(p.rt.manifest.ID, "ignored notification: "+method)
			return nil
		}
		var result any
		var rpcErr *rpcError
		if method == "host/log" || method == "host/storage.get" || method == "host/storage.set" {
			result, rpcErr = p.rt.handleHostRequest(p, method, params)
		} else {
			rpcErr = &rpcError{Code: -32601, Message: "未找到宿主方法：" + method}
		}
		response := rpcResponse{JSONRPC: "2.0", ID: rawID}
		if rpcErr != nil {
			response.Error = rpcErr
		} else {
			if result == nil {
				result = map[string]any{}
			}
			response.Result = result
		}
		payload, err := json.Marshal(response)
		if err != nil {
			return fmt.Errorf("插件协议错误：无法编码宿主响应：%w", err)
		}
		if !p.writeRaw(append(payload, '\n')) {
			return errors.New("写入插件响应失败")
		}
		return nil
	}
	if !idPresent {
		return errors.New("插件协议错误：响应缺少 id")
	}
	key := strings.TrimSpace(string(rawID))
	rawError, hasError := object["error"]
	if hasError && string(bytes.TrimSpace(rawError)) != "null" {
		var rpcErr rpcError
		if err := json.Unmarshal(rawError, &rpcErr); err != nil {
			return errors.New("插件协议错误：error 字段格式无效")
		}
		if strings.TrimSpace(rpcErr.Message) == "" {
			rpcErr.Message = "插件返回了未知错误"
		}
		p.settlePending(key, callResult{err: &rpcErr})
		return nil
	}
	rawResult, hasResult := object["result"]
	if !hasResult {
		return errors.New("插件协议错误：响应缺少 result 或 error")
	}
	p.settlePending(key, callResult{result: append(json.RawMessage(nil), rawResult...)})
	return nil
}

type logParams struct {
	Level   string `json:"level"`
	Message string `json:"message"`
}

type storageGetParams struct {
	Key string `json:"key"`
}

type storageSetParams struct {
	Key   string          `json:"key"`
	Value json.RawMessage `json:"value"`
}

func decodeHostParams(raw json.RawMessage, target any) *rpcError {
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 || string(trimmed) == "null" {
		trimmed = []byte("{}")
	}
	decoder := json.NewDecoder(bytes.NewReader(trimmed))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(target); err != nil {
		return &rpcError{Code: -32602, Message: "宿主方法参数无效：" + err.Error()}
	}
	var extra any
	if err := decoder.Decode(&extra); !errors.Is(err, io.EOF) {
		return &rpcError{Code: -32602, Message: "宿主方法参数无效"}
	}
	return nil
}

func (rt *pluginRuntime) handleHostRequest(p *pluginProcess, method string, params json.RawMessage) (any, *rpcError) {
	switch method {
	case "host/log":
		var input logParams
		if rpcErr := decodeHostParams(params, &input); rpcErr != nil {
			return nil, rpcErr
		}
		level := strings.ToLower(strings.TrimSpace(input.Level))
		switch level {
		case "", "debug", "info", "warn", "warning", "error":
		default:
			return nil, &rpcError{Code: -32602, Message: "日志级别无效"}
		}
		message := strings.TrimSpace(input.Message)
		if message == "" || len(message) > 4096 || !utf8.ValidString(message) {
			return nil, &rpcError{Code: -32602, Message: "日志内容无效"}
		}
		rt.manager.appendLog(rt.manifest.ID, "[log] "+message)
		return map[string]any{}, nil
	case "host/storage.get", "host/storage.set":
		if !rt.allows(PermissionStorage) {
			return nil, &rpcError{Code: -32003, Message: "permission_denied: 插件未获得 storage 权限"}
		}
		if method == "host/storage.get" {
			var input storageGetParams
			if rpcErr := decodeHostParams(params, &input); rpcErr != nil {
				return nil, rpcErr
			}
			if !logKeyPattern.MatchString(input.Key) {
				return nil, &rpcError{Code: -32602, Message: "存储键名无效"}
			}
			value, err := rt.storageGet(input.Key)
			if err != nil {
				return nil, &rpcError{Code: -32000, Message: "读取插件存储失败：" + err.Error()}
			}
			return map[string]any{"value": value}, nil
		}
		var input storageSetParams
		if rpcErr := decodeHostParams(params, &input); rpcErr != nil {
			return nil, rpcErr
		}
		if !logKeyPattern.MatchString(input.Key) {
			return nil, &rpcError{Code: -32602, Message: "存储键名无效"}
		}
		value := bytes.TrimSpace(input.Value)
		if len(value) == 0 || len(value) > maxStorageValue || !json.Valid(value) {
			return nil, &rpcError{Code: -32602, Message: "存储值必须是有效的 JSON 且不超过 64 KiB"}
		}
		if err := rt.storageSet(input.Key, value); err != nil {
			return nil, &rpcError{Code: -32000, Message: "写入插件存储失败：" + err.Error()}
		}
		return map[string]any{}, nil
	default:
		return nil, &rpcError{Code: -32601, Message: "未找到宿主方法：" + method}
	}
}

func (rt *pluginRuntime) allows(permission string) bool {
	for _, item := range rt.manifest.Permissions {
		if item == permission {
			return true
		}
	}
	return false
}

func (rt *pluginRuntime) storageGet(key string) (json.RawMessage, error) {
	rt.storageMu.Lock()
	defer rt.storageMu.Unlock()
	storage, err := rt.readStorageLocked()
	if err != nil {
		return nil, err
	}
	value, exists := storage[key]
	if !exists {
		return json.RawMessage("null"), nil
	}
	return append(json.RawMessage(nil), value...), nil
}

func (rt *pluginRuntime) storageSet(key string, value json.RawMessage) error {
	rt.storageMu.Lock()
	defer rt.storageMu.Unlock()
	storage, err := rt.readStorageLocked()
	if err != nil {
		return err
	}
	storage[key] = append(json.RawMessage(nil), value...)
	encoded, err := json.Marshal(storage)
	if err != nil {
		return err
	}
	if len(encoded) > maxStorageBytes {
		return fmt.Errorf("插件存储超过 %d KiB 上限", maxStorageBytes>>10)
	}
	if err := os.MkdirAll(filepath.Dir(rt.manager.storagePath(rt.manifest.ID)), 0o755); err != nil {
		return err
	}
	return writeFileAtomic(rt.manager.storagePath(rt.manifest.ID), encoded)
}

func (rt *pluginRuntime) readStorageLocked() (map[string]json.RawMessage, error) {
	storage := map[string]json.RawMessage{}
	data, err := os.ReadFile(rt.manager.storagePath(rt.manifest.ID))
	if errors.Is(err, os.ErrNotExist) {
		return storage, nil
	}
	if err != nil {
		return nil, err
	}
	if len(data) > maxStorageBytes {
		return nil, errors.New("插件存储文件超过大小限制")
	}
	if err := json.Unmarshal(data, &storage); err != nil {
		return nil, fmt.Errorf("插件存储文件损坏：%w", err)
	}
	return storage, nil
}

// pluginRuntime owns one plugin's process lifecycle. rt.mu serializes process
// start/stop and host-to-plugin calls; snapshot fields are guarded by snapMu so
// listing never blocks behind a slow hook.
type pluginRuntime struct {
	manager   *Manager
	manifest  Manifest
	entry     stateEntry
	directory string

	mu        sync.Mutex
	proc      *pluginProcess
	starts    []time.Time
	storageMu sync.Mutex

	// idleMu guards the idle-stop timer independently from rt.mu so protocol
	// activity can reset the timer without blocking on an in-flight hook.
	idleMu     sync.Mutex
	idleTimer  *time.Timer
	idleGen    uint64
	idleActive int

	retired atomic.Bool

	snapMu    sync.Mutex
	running   bool
	pid       int
	lastError string
	restarts  int
	idleSince string
}

type runtimeSnapshot struct {
	running   bool
	pid       int
	lastError string
	restarts  int
	idleSince string
}

func newPluginRuntime(manager *Manager, manifest Manifest, entry stateEntry, directory string) *pluginRuntime {
	return &pluginRuntime{
		manager:   manager,
		manifest:  manifest,
		entry:     entry,
		directory: directory,
	}
}

func (rt *pluginRuntime) snapshot() runtimeSnapshot {
	rt.snapMu.Lock()
	defer rt.snapMu.Unlock()
	return runtimeSnapshot{
		running:   rt.running,
		pid:       rt.pid,
		lastError: rt.lastError,
		restarts:  rt.restarts,
		idleSince: rt.idleSince,
	}
}

func (rt *pluginRuntime) setSnapshot(running bool, pid int, lastError string) {
	rt.snapMu.Lock()
	rt.running = running
	rt.pid = pid
	rt.lastError = lastError
	rt.idleSince = ""
	rt.snapMu.Unlock()
}

// setStopped clears the running/pid/idle markers. When clearError is false
// (timeout, crash cleanup, idle stop) the most recent error is preserved.
func (rt *pluginRuntime) setStopped(clearError bool) {
	rt.snapMu.Lock()
	rt.running = false
	rt.pid = 0
	rt.idleSince = ""
	if clearError {
		rt.lastError = ""
	}
	rt.snapMu.Unlock()
}

func (rt *pluginRuntime) processExited(p *pluginProcess, failure error) {
	// Must not lock rt.mu: the caller of a failed hook holds rt.mu while it
	// waits for p.done. Stale dead process pointers are cleared by startLocked.
	rt.cancelIdleTimer()
	rt.snapMu.Lock()
	rt.running = false
	rt.pid = 0
	rt.idleSince = ""
	if !p.intended.Load() {
		message := "插件进程意外退出"
		if failure != nil {
			message += "：" + failure.Error()
		}
		rt.lastError = message
		rt.manager.appendLog(rt.manifest.ID, message)
	}
	rt.snapMu.Unlock()
}

func (rt *pluginRuntime) idleTimeout() time.Duration {
	if rt.manager == nil {
		return 0
	}
	return rt.manager.policy.idleTimeout
}

// cancelIdleTimer stops any pending idle timer and invalidates its generation
// so a callback that already fired can no longer stop the process.
func (rt *pluginRuntime) cancelIdleTimer() {
	rt.idleMu.Lock()
	rt.idleGen++
	if rt.idleTimer != nil {
		rt.idleTimer.Stop()
		rt.idleTimer = nil
	}
	rt.idleMu.Unlock()
}

// resetIdleTimer records activity and restarts the idle countdown. It only
// takes idleMu so callers may invoke it while rt.mu is held or from the
// process read loop.
func (rt *pluginRuntime) resetIdleTimer() {
	timeout := rt.idleTimeout()
	rt.idleMu.Lock()
	rt.resetIdleTimerLocked(timeout)
	rt.idleMu.Unlock()
}

func (rt *pluginRuntime) resetIdleTimerLocked(timeout time.Duration) {
	rt.idleGen++
	if rt.idleTimer != nil {
		rt.idleTimer.Stop()
		rt.idleTimer = nil
	}
	generation := rt.idleGen
	// Never arm a timer while protocol traffic is mid-handler; end of the
	// activity scope rearms it.
	if timeout > 0 && rt.idleActive == 0 && !rt.retired.Load() {
		rt.idleTimer = time.AfterFunc(timeout, func() {
			rt.handleIdleTimeout(generation)
		})
	}
}

func (rt *pluginRuntime) beginProtocolActivity() {
	timeout := rt.idleTimeout()
	rt.idleMu.Lock()
	rt.idleActive++
	rt.resetIdleTimerLocked(timeout)
	rt.idleMu.Unlock()
}

func (rt *pluginRuntime) endProtocolActivity() {
	rt.idleMu.Lock()
	if rt.idleActive > 0 {
		rt.idleActive--
	}
	active := rt.idleActive
	if active == 0 {
		rt.resetIdleTimerLocked(rt.idleTimeout())
	}
	rt.idleMu.Unlock()
}

func (rt *pluginRuntime) handleIdleTimeout(generation uint64) {
	rt.mu.Lock()
	defer rt.mu.Unlock()
	if rt.retired.Load() {
		return
	}
	timeout := rt.idleTimeout()
	rt.idleMu.Lock()
	if rt.idleTimer == nil || rt.idleGen != generation || timeout <= 0 || rt.idleActive > 0 {
		rt.idleMu.Unlock()
		return
	}
	rt.idleTimer = nil
	rt.idleGen++
	rt.idleMu.Unlock()
	p := rt.proc
	if p == nil || !p.isAlive() {
		return
	}
	// Holding rt.mu serializes the stop with invoke calls and with a fresh
	// startLocked call that may be waiting for this idle stop to finish.
	rt.stopProcessLocked(p, false)
	rt.cancelIdleTimer()
	if rt.retired.Load() {
		// A concurrent disable/uninstall/close won the race; shutdown will
		// clear the runtime state, so do not record an idle stop.
		return
	}
	rt.starts = nil
	// Record the idle-stop log before publishing the idle status so observers
	// that see the plugin become idle can also observe the corresponding log.
	rt.manager.appendLog(rt.manifest.ID, fmt.Sprintf("idle-stopped after %s", timeout))
	rt.snapMu.Lock()
	rt.idleSince = time.Now().UTC().Format(time.RFC3339)
	rt.restarts = 0
	rt.snapMu.Unlock()
}

func (rt *pluginRuntime) hostMethods() []string {
	methods := []string{"host/log"}
	if rt.allows(PermissionStorage) {
		methods = append(methods, "host/storage.get", "host/storage.set")
	}
	return methods
}

func (rt *pluginRuntime) spawn() (*pluginProcess, error) {
	digest, err := DigestDirectory(rt.directory)
	if err != nil {
		return nil, fmt.Errorf("校验插件文件完整性失败：%w", err)
	}
	if digest != rt.entry.Digest {
		return nil, errors.New("插件文件已被修改，完整性校验失败；请重新安装该插件")
	}
	commandPath, err := resolveInstalledCommand(rt.directory, rt.manifest.Runtime.Command)
	if err != nil {
		return nil, err
	}
	tree, err := newProcessTree(rt.manager.policy)
	if err != nil {
		return nil, fmt.Errorf("初始化插件进程隔离失败：%w", err)
	}
	attached := false
	defer func() {
		if !attached {
			tree.close()
		}
	}()
	cmd := exec.Command(commandPath, rt.manifest.Runtime.Args...)
	cmd.Dir = rt.directory
	cmd.Env = sanitizedEnvironment(rt.manifest)
	tree.configure(cmd)
	stdin, err := cmd.StdinPipe()
	if err != nil {
		return nil, fmt.Errorf("创建插件标准输入失败：%w", err)
	}
	stdout, err := cmd.StdoutPipe()
	if err != nil {
		_ = stdin.Close()
		return nil, fmt.Errorf("创建插件标准输出失败：%w", err)
	}
	stderr, err := cmd.StderrPipe()
	if err != nil {
		_ = stdin.Close()
		_ = stdout.Close()
		return nil, fmt.Errorf("创建插件标准错误失败：%w", err)
	}
	if err := cmd.Start(); err != nil {
		_ = stdin.Close()
		_ = stdout.Close()
		_ = stderr.Close()
		return nil, fmt.Errorf("启动插件进程失败：%w", err)
	}
	if err := tree.attach(cmd); err != nil {
		// Fail closed: never leave an uncontained plugin process running.
		_ = stdin.Close()
		_ = stdout.Close()
		_ = stderr.Close()
		if cmd.Process != nil {
			_ = cmd.Process.Kill()
		}
		_ = cmd.Wait()
		return nil, fmt.Errorf("绑定插件进程隔离失败：%w", err)
	}
	attached = true
	p := &pluginProcess{
		rt:      rt,
		cmd:     cmd,
		tree:    tree,
		stdin:   stdin,
		stdout:  stdout,
		writeCh: make(chan []byte, 16),
		done:    make(chan struct{}),
		pending: map[string]chan callResult{},
	}
	go p.writerLoop()
	go pumpStderr(rt, stderr)
	go p.run()
	return p, nil
}

func resolveInstalledCommand(directory, command string) (string, error) {
	candidates := []string{command}
	if !strings.HasSuffix(strings.ToLower(command), ".exe") {
		candidates = append(candidates, command+".exe")
	}
	for _, candidate := range candidates {
		full := filepath.Join(directory, filepath.FromSlash(candidate))
		relative, err := filepath.Rel(directory, full)
		if err != nil || relative == ".." || strings.HasPrefix(relative, ".."+string(filepath.Separator)) || filepath.IsAbs(relative) {
			return "", errors.New("插件运行时命令路径无效")
		}
		info, err := os.Stat(full)
		if err != nil || !info.Mode().IsRegular() {
			continue
		}
		return full, nil
	}
	return "", fmt.Errorf("插件运行时命令不存在：%s", command)
}

func sanitizedEnvironment(manifest Manifest) []string {
	allowed := map[string]bool{
		"SYSTEMROOT": true, "WINDIR": true, "COMSPEC": true, "PATHEXT": true,
		"TEMP": true, "TMP": true, "HOME": true, "LANG": true, "LC_ALL": true,
	}
	env := []string{}
	for _, item := range os.Environ() {
		name, _, _ := strings.Cut(item, "=")
		if allowed[strings.ToUpper(name)] {
			env = append(env, item)
		}
	}
	env = append(env, "LINKPILOT_PLUGIN_ID="+manifest.ID, "LINKPILOT_PLUGIN_VERSION="+manifest.Version)
	return env
}

func pumpStderr(rt *pluginRuntime, reader io.ReadCloser) {
	defer reader.Close()
	buffered := bufio.NewReaderSize(reader, 16<<10)
	line := make([]byte, 0, 256)
	for {
		chunk, isPrefix, err := buffered.ReadLine()
		if len(chunk) > 0 {
			if len(line)+len(chunk) <= 8192 {
				line = append(line, chunk...)
			}
		}
		if !isPrefix {
			if len(bytes.TrimSpace(line)) > 0 {
				rt.manager.appendLog(rt.manifest.ID, "[stderr] "+string(line))
			}
			line = line[:0]
		}
		if err != nil {
			return
		}
	}
}

func (rt *pluginRuntime) initializeParams() map[string]any {
	permissions := rt.manifest.Permissions
	if permissions == nil {
		permissions = []string{}
	}
	return map[string]any{
		"protocol": ProtocolVersion,
		"host_api": HostAPIVersion,
		"plugin": map[string]any{
			"id":          rt.manifest.ID,
			"version":     rt.manifest.Version,
			"permissions": append([]string(nil), permissions...),
		},
		"config":       copyConfig(rt.entry.Config),
		"host_methods": rt.hostMethods(),
	}
}

func (rt *pluginRuntime) retire() {
	rt.retired.Store(true)
	rt.cancelIdleTimer()
}

func (rt *pluginRuntime) startLocked() (*pluginProcess, error) {
	if rt.retired.Load() {
		return nil, errors.New("插件已停用或卸载")
	}
	if rt.proc != nil && rt.proc.isAlive() {
		rt.resetIdleTimer()
		return rt.proc, nil
	}
	rt.proc = nil
	now := time.Now()
	window := rt.starts[:0]
	for _, started := range rt.starts {
		if now.Sub(started) < rt.manager.policy.restartWindow {
			window = append(window, started)
		}
	}
	rt.starts = window
	if len(rt.starts) >= rt.manager.policy.maxRestartsPerWindow {
		message := "插件多次异常退出，已暂停自动重启；请禁用后重新启用"
		rt.setSnapshot(false, 0, message)
		return nil, errors.New(message)
	}
	p, err := rt.spawn()
	if err != nil {
		rt.setSnapshot(false, 0, err.Error())
		rt.manager.appendLog(rt.manifest.ID, err.Error())
		return nil, err
	}
	rt.starts = append(rt.starts, now)
	rt.proc = p
	rt.snapMu.Lock()
	rt.restarts = len(rt.starts) - 1
	rt.snapMu.Unlock()
	rt.setSnapshot(true, p.cmd.Process.Pid, "")
	rt.manager.appendLog(rt.manifest.ID, fmt.Sprintf("started pid=%d version=%s", p.cmd.Process.Pid, rt.manifest.Version))

	ctx, cancel := context.WithTimeout(context.Background(), initializeTimeout)
	defer cancel()
	_, rpcErr, err := p.call(ctx, "plugin.initialize", rt.initializeParams())
	if err == nil && rpcErr != nil {
		err = fmt.Errorf("插件初始化失败：%s", rpcErr.Message)
	}
	if err != nil {
		p.setReason(err)
		rt.snapMu.Lock()
		if !p.intended.Load() {
			rt.lastError = err.Error()
		}
		rt.snapMu.Unlock()
		rt.terminateLocked(p)
		rt.manager.appendLog(rt.manifest.ID, "initialize failed: "+err.Error())
		return nil, err
	}
	rt.setSnapshot(true, p.cmd.Process.Pid, "")
	rt.resetIdleTimer()
	return p, nil
}

func (rt *pluginRuntime) terminateLocked(p *pluginProcess) {
	if p == nil {
		return
	}
	rt.cancelIdleTimer()
	p.intended.Store(true)
	p.kill()
	select {
	case <-p.done:
	case <-time.After(stopWaitTimeout):
	}
	if rt.proc == p {
		rt.proc = nil
	}
	rt.setStopped(false)
	// A shutdown response handled during the graceful stop may have re-armed
	// the idle timer; a stopped process must never keep one pending.
	rt.cancelIdleTimer()
}

// stopProcessLocked gracefully stops p (plugin.shutdown, stdin EOF, then forced
// tree kill) and clears rt.proc. It leaves the idle timer cancelled.
func (rt *pluginRuntime) stopProcessLocked(p *pluginProcess, clearError bool) {
	rt.cancelIdleTimer()
	p.intended.Store(true)
	if p.isAlive() {
		ctx, cancel := context.WithTimeout(context.Background(), shutdownTimeout)
		_, _, _ = p.call(ctx, "plugin.shutdown", map[string]any{})
		cancel()
		// Closing stdin is the fallback EOF signal for plugins that ignore or
		// miss plugin.shutdown.
		_ = p.stdin.Close()
		select {
		case <-p.done:
		case <-time.After(stopWaitTimeout):
			p.kill()
			select {
			case <-p.done:
			case <-time.After(stopWaitTimeout):
			}
		}
	}
	if rt.proc == p {
		rt.proc = nil
	}
	rt.setStopped(clearError)
	rt.cancelIdleTimer()
}

func (rt *pluginRuntime) stopLocked() {
	p := rt.proc
	if p == nil {
		rt.cancelIdleTimer()
		rt.setSnapshot(false, 0, "")
		return
	}
	rt.stopProcessLocked(p, true)
	rt.manager.appendLog(rt.manifest.ID, "stopped")
}

func (rt *pluginRuntime) invoke(ctx context.Context, method string, params any, timeout time.Duration) (json.RawMessage, error) {
	rt.mu.Lock()
	defer rt.mu.Unlock()
	p, err := rt.startLocked()
	if err != nil {
		return nil, err
	}
	// Runs before rt.mu.Unlock, so a timer that fired during the in-flight call
	// observes the bumped generation and does not stop the process.
	defer rt.resetIdleTimer()
	callCtx, cancel := context.WithTimeout(ctx, timeout)
	defer cancel()
	result, rpcErr, err := p.call(callCtx, method, params)
	if err == nil && rpcErr != nil {
		rt.manager.appendLog(rt.manifest.ID, fmt.Sprintf("hook %s returned error: %s", method, rpcErr.Message))
		return nil, fmt.Errorf("插件执行失败：%s", rpcErr.Message)
	}
	if err != nil {
		if errors.Is(err, context.DeadlineExceeded) {
			timeoutErr := fmt.Errorf("插件调用超时（超过 %d 毫秒）", timeout.Milliseconds())
			p.setReason(timeoutErr)
			rt.manager.appendLog(rt.manifest.ID, fmt.Sprintf("hook %s timed out after %s", method, timeout))
			rt.terminateLocked(p)
			rt.snapMu.Lock()
			rt.lastError = timeoutErr.Error()
			rt.snapMu.Unlock()
			return nil, timeoutErr
		}
		if errors.Is(err, context.Canceled) {
			return nil, errors.New("插件调用已取消")
		}
		rt.snapMu.Lock()
		rt.lastError = err.Error()
		rt.snapMu.Unlock()
		return nil, fmt.Errorf("插件进程异常：%w", err)
	}
	return result, nil
}

func (rt *pluginRuntime) shutdown() {
	rt.mu.Lock()
	defer rt.mu.Unlock()
	rt.stopLocked()
}
