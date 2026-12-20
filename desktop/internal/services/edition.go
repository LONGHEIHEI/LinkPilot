package services

import (
	"fmt"
	"strings"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/envcompat"
)

// EditionEnv selects the update channel and installer asset family. Wails
// keeps the historical default when the variable is unset so existing desktop
// installs continue to see the original Wails update channel.
const EditionEnv = "LINKPILOT_EDITION"

type Edition string

const (
	EditionWails Edition = "wails"
	EditionCPUI  Edition = "cpui"
)

// ParseEdition accepts an empty value (Wails default), "wails" or "cpui".
func ParseEdition(value string) (Edition, error) {
	switch strings.ToLower(strings.TrimSpace(value)) {
	case "", string(EditionWails):
		return EditionWails, nil
	case string(EditionCPUI):
		return EditionCPUI, nil
	default:
		return "", fmt.Errorf("unsupported %s value %q (want wails or cpui)", EditionEnv, value)
	}
}

// EditionFromEnvironment reads LINKPILOT_EDITION (falling back to the legacy
// HYPOMUX_EDITION name only when the canonical variable is unset). Invalid
// values fail closed so a misconfigured process never falls back to the wrong
// update channel.
func EditionFromEnvironment() (Edition, error) {
	return ParseEdition(envcompat.Getenv("EDITION"))
}

func normalizeEdition(edition Edition) Edition {
	if strings.EqualFold(strings.TrimSpace(string(edition)), string(EditionCPUI)) {
		return EditionCPUI
	}
	return EditionWails
}
