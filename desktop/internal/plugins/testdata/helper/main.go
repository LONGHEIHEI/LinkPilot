// Test helper executable speaking the LinkPilot JSONL plugin protocol.
package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"os/exec"
	"strings"
	"sync"
	"time"
)

type envelope struct {
	JSONRPC string          `json:"jsonrpc"`
	ID      json.RawMessage `json:"id,omitempty"`
	Method  string          `json:"method,omitempty"`
	Params  json.RawMessage `json:"params,omitempty"`
	Result  any             `json:"result,omitempty"`
	Error   *rpcErr         `json:"error,omitempty"`
}

type rpcErr struct {
	Code    int    `json:"code"`
	Message string `json:"message"`
}

type hostResult struct {
	Error *rpcErr
}

var (
	writeMu sync.Mutex
	cfgMu   sync.Mutex
	config  = map[string]any{}
	pending = map[string]chan hostResult{}
	nextID  int

	heldMemory [][]byte
)

func mode() string {
	if len(os.Args) > 1 {
		return os.Args[1]
	}
	return "normal"
}

func writeLine(value any) {
	data, err := json.Marshal(value)
	if err != nil {
		return
	}
	writeMu.Lock()
	_, _ = os.Stdout.Write(append(data, '\n'))
	writeMu.Unlock()
}

func respond(id json.RawMessage, result any, rpcError *rpcErr) {
	message := envelope{JSONRPC: "2.0", ID: id}
	if rpcError != nil {
		message.Error = rpcError
	} else {
		message.Result = result
	}
	writeLine(message)
}

func callHost(method string, params any) (any, *rpcErr) {
	writeMu.Lock()
	nextID++
	id := nextID
	key := fmt.Sprintf("%d", id)
	waiter := make(chan hostResult, 1)
	pending[key] = waiter
	raw, _ := json.Marshal(id)
	payload, _ := json.Marshal(envelope{JSONRPC: "2.0", ID: raw, Method: method, Params: mustRaw(params)})
	_, _ = os.Stdout.Write(append(payload, '\n'))
	writeMu.Unlock()
	select {
	case result := <-waiter:
		return nil, result.Error
	case <-time.After(3 * time.Second):
		return nil, &rpcErr{Code: -32000, Message: "host call timeout"}
	}
}

func mustRaw(value any) json.RawMessage {
	data, _ := json.Marshal(value)
	return data
}

func currentDomain() string {
	cfgMu.Lock()
	defer cfgMu.Unlock()
	if value, ok := config["domain"].(string); ok && value != "" {
		return value
	}
	return "plugin.example.com"
}

func configString(key string) string {
	cfgMu.Lock()
	defer cfgMu.Unlock()
	value, _ := config[key].(string)
	return value
}

func spawnChild() {
	self, err := os.Executable()
	if err != nil {
		return
	}
	cmd := exec.Command(self, "child-sleep")
	if err := cmd.Start(); err != nil {
		return
	}
	if path := configString("pid_file"); path != "" {
		file, err := os.OpenFile(path, os.O_CREATE|os.O_WRONLY|os.O_APPEND, 0o644)
		if err == nil {
			_, _ = fmt.Fprintf(file, "%d\n", cmd.Process.Pid)
			_ = file.Close()
		}
	}
	go func() { _ = cmd.Wait() }()
}

func main() {
	if mode() == "child-sleep" {
		time.Sleep(time.Hour)
		return
	}
	reader := bufio.NewReaderSize(os.Stdin, 64<<10)
	for {
		line, err := reader.ReadBytes('\n')
		if len(line) > 0 {
			handleLine(strings.TrimSpace(string(line)))
		}
		if err != nil {
			return
		}
	}
}

func handleLine(line string) {
	if line == "" {
		return
	}
	var message envelope
	if err := json.Unmarshal([]byte(line), &message); err != nil {
		return
	}
	if message.Method == "" {
		key := strings.TrimSpace(string(message.ID))
		waiter := pending[key]
		delete(pending, key)
		if waiter != nil {
			waiter <- hostResult{Error: message.Error}
		}
		return
	}
	go handleRequest(message)
}

func handleRequest(message envelope) {
	switch message.Method {
	case "plugin.initialize":
		if mode() == "init-fail" {
			respond(message.ID, nil, &rpcErr{Code: -32000, Message: "初始化按测试要求失败"})
			return
		}
		var params struct {
			Config map[string]any `json:"config"`
		}
		if json.Unmarshal(message.Params, &params) == nil && params.Config != nil {
			cfgMu.Lock()
			config = params.Config
			cfgMu.Unlock()
		}
		if mode() == "fail-config" && params.Config["domain"] == "bad.example.com" {
			respond(message.ID, nil, &rpcErr{Code: -32000, Message: "配置值被测试拒绝"})
			return
		}
		respond(message.ID, map[string]any{}, nil)
	case "plugin.shutdown":
		respond(message.ID, map[string]any{}, nil)
	case "hooks/routing.rules":
		handleHook(message)
	default:
		respond(message.ID, nil, &rpcErr{Code: -32601, Message: "unknown method"})
	}
}

func handleHook(message envelope) {
	switch mode() {
	case "crash":
		os.Exit(2)
	case "child":
		spawnChild()
	case "child-crash":
		spawnChild()
		os.Exit(2)
	case "child-hang":
		spawnChild()
		time.Sleep(time.Hour)
		return
	case "gate":
		if path := configString("started_file"); path != "" {
			_ = os.WriteFile(path, []byte("started"), 0o644)
		}
		if path := configString("release_file"); path != "" {
			deadline := time.Now().Add(20 * time.Second)
			for time.Now().Before(deadline) {
				if _, err := os.Stat(path); err == nil {
					break
				}
				time.Sleep(10 * time.Millisecond)
			}
		}
	case "memory":
		for i := 0; i < 2048; i++ {
			chunk := make([]byte, 1<<20)
			for offset := 0; offset < len(chunk); offset += 4096 {
				chunk[offset] = byte(offset)
			}
			heldMemory = append(heldMemory, chunk)
		}
		respond(message.ID, nil, &rpcErr{Code: -32000, Message: "memory allocation survived"})
		return
	case "hang":
		time.Sleep(time.Hour)
		return
	case "malformed":
		writeMu.Lock()
		_, _ = os.Stdout.WriteString("not-json\n")
		writeMu.Unlock()
		time.Sleep(5 * time.Second)
		return
	case "oversize":
		writeMu.Lock()
		_, _ = os.Stdout.WriteString(strings.Repeat("a", (1<<20)+10) + "\n")
		writeMu.Unlock()
		time.Sleep(5 * time.Second)
		return
	case "error":
		respond(message.ID, nil, &rpcErr{Code: -32000, Message: "boom"})
		return
	case "storage":
		if _, err := callHost("host/log", map[string]any{"level": "info", "message": "storage hook running"}); err != nil {
			respond(message.ID, nil, &rpcErr{Code: -32000, Message: "log failed: " + err.Message})
			return
		}
		if _, err := callHost("host/storage.set", map[string]any{"key": "last_domain", "value": currentDomain()}); err != nil {
			respond(message.ID, nil, &rpcErr{Code: -32000, Message: "storage error: " + err.Message})
			return
		}
		if _, err := callHost("host/storage.get", map[string]any{"key": "last_domain"}); err != nil {
			respond(message.ID, nil, &rpcErr{Code: -32000, Message: "storage error: " + err.Message})
			return
		}
	}
	respond(message.ID, map[string]any{
		"rules": []map[string]string{{"match_type": "domain", "value": currentDomain()}},
	}, nil)
}
