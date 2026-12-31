//go:build !windows

package plugins

import (
	"os/exec"
	"syscall"
)

func configureProcessAttributes(cmd *exec.Cmd) {}

func processAttributes(attributes *syscall.SysProcAttr) *syscall.SysProcAttr {
	return attributes
}
