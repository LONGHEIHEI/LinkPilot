//go:build windows

package main

import (
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/Hypostasis-Cat/HypoMux/engine/internal/fileintegrity"
)

// verifyDesktopHostProcess pins the process serving the host pipe to the
// installed HypoMux desktop application. The serve-pipe arguments (--pipe
// included) are chosen by whoever launches the elevated engine, so a caller
// cannot be trusted to identify the host; the engine derives the expectation
// from sources it controls itself.
func verifyDesktopHostProcess(serverPID uint32) error {
	serverPath, err := processExecutablePath(serverPID)
	if err != nil {
		return err
	}
	serverCanonical, err := canonicalRegularFile(serverPath, "desktop host executable")
	if err != nil {
		return err
	}
	return verifyDesktopHostImage(serverCanonical, serverPID)
}

// verifyDesktopHostImage accepts a host executable that is either the
// SHA-256-pinned desktop executable from the HKLM Core Service policy or the
// desktop executable of the layout this engine itself belongs to. An
// attacker's pipe server matches neither.
func verifyDesktopHostImage(serverCanonical string, serverPID uint32) error {
	if policy, policyErr := loadCoreServicePolicy(); policyErr == nil {
		// Wails pins hypomux.exe as both desktop and client. CPUI pins
		// hypomux-ui.exe as the desktop and hypomux-backend.exe as the Core
		// client; the backend also serves the host pipe via its own fallback
		// launcher, so both pinned images are trusted pipe hosts.
		for _, pinned := range []struct {
			path   string
			digest string
		}{
			{path: policy.ClientPath, digest: policy.ClientSHA256},
			{path: policy.DesktopPath, digest: policy.DesktopSHA256},
		} {
			matched, err := verifyPinnedHostImage(serverCanonical, serverPID, pinned.path, pinned.digest)
			if err != nil {
				return err
			}
			if matched {
				return nil
			}
		}
	}
	for _, candidate := range siblingDesktopHostPaths() {
		expected, err := canonicalRegularFile(candidate, "HypoMux desktop executable")
		if err != nil {
			continue
		}
		if strings.EqualFold(filepath.Clean(serverCanonical), filepath.Clean(expected)) {
			return nil
		}
	}
	return fmt.Errorf("reject unexpected desktop host executable for PID %d", serverPID)
}

func verifyPinnedHostImage(serverCanonical string, serverPID uint32, path string, digest string) (bool, error) {
	expected, err := canonicalRegularFile(path, "trusted HypoMux desktop executable")
	if err != nil {
		return false, nil
	}
	if !strings.EqualFold(filepath.Clean(serverCanonical), filepath.Clean(expected)) {
		return false, nil
	}
	if err := fileintegrity.VerifySHA256(expected, digest); err != nil {
		return true, fmt.Errorf("reject modified desktop host executable for PID %d: %w", serverPID, err)
	}
	return true, nil
}

// siblingDesktopHostPaths derives where the installed desktop/backend images
// may sit relative to this engine: one level up in the installed layout
// (<install>\bin\hypomux-engine.exe) or beside the engine in the development
// layout (desktop\bin). CPUI installs hypomux-ui.exe and hypomux-backend.exe
// alongside each other, while Wails installs hypomux.exe.
func siblingDesktopHostPaths() []string {
	enginePath, err := os.Executable()
	if err != nil {
		return nil
	}
	engine, err := canonicalRegularFile(enginePath, "Core engine executable")
	if err != nil {
		return nil
	}
	bin := filepath.Dir(engine)
	directories := []string{filepath.Dir(bin), bin}
	names := []string{"hypomux.exe", "hypomux-ui.exe", "hypomux-backend.exe"}
	paths := make([]string, 0, len(directories)*len(names))
	for _, directory := range directories {
		for _, name := range names {
			paths = append(paths, filepath.Join(directory, name))
		}
	}
	return paths
}
