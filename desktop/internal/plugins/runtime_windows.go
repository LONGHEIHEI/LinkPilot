//go:build windows

package plugins

import (
	"os/exec"
	"syscall"
)

func configureProcessAttributes(cmd *exec.Cmd) {}

func processAttributes(attributes *syscall.SysProcAttr) *syscall.SysProcAttr {
	if attributes == nil {
		attributes = &syscall.SysProcAttr{}
	}
	// Plugins are background helpers; never flash a console window.
	attributes.HideWindow = true
	return attributes
}
