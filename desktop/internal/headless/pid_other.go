//go:build !windows

package headless

import "os"

func currentPID() int { return os.Getpid() }
