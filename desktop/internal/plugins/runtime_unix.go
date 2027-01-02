//go:build !windows && unix

package plugins

import (
	"errors"
	"os/exec"
	"sync"
	"syscall"
)

// unixProcessTree starts the plugin in its own process group and kills the
// whole group on termination or containment close.
type unixProcessTree struct {
	mu     sync.Mutex
	pgid   int
	killed bool
	closed bool
}

func newProcessTree(runtimePolicy) (processTree, error) {
	return &unixProcessTree{}, nil
}

func (t *unixProcessTree) configure(cmd *exec.Cmd) {
	if cmd.SysProcAttr == nil {
		cmd.SysProcAttr = &syscall.SysProcAttr{}
	}
	cmd.SysProcAttr.Setpgid = true
}

func (t *unixProcessTree) attach(cmd *exec.Cmd) error {
	if cmd.Process == nil {
		return errors.New("插件进程句柄不可用")
	}
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.closed {
		return errors.New("插件进程组已关闭")
	}
	t.pgid = cmd.Process.Pid
	return nil
}

func (t *unixProcessTree) terminate() {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.killGroupLocked()
}

func (t *unixProcessTree) close() {
	t.mu.Lock()
	defer t.mu.Unlock()
	t.killGroupLocked()
	t.closed = true
}

func (t *unixProcessTree) killGroupLocked() {
	if t.killed || t.pgid <= 0 {
		return
	}
	t.killed = true
	_ = syscall.Kill(-t.pgid, syscall.SIGKILL)
}
