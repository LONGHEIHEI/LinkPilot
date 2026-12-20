package services

import (
	"fmt"
	"os"
	"strings"
)

// EditionEnv selects the update channel and installer asset family. Wails
// keeps the historical default when the variable is unset so existing desktop
// installs continue to see the original Wails update channel.
const EditionEnv = "HYPOMUX_EDITION"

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

// EditionFromEnvironment reads HYPOMUX_EDITION. Invalid values fail closed so
// a misconfigured process never falls back to the wrong update channel.
func EditionFromEnvironment() (Edition, error) {
	return ParseEdition(os.Getenv(EditionEnv))
}

func normalizeEdition(edition Edition) Edition {
	if strings.EqualFold(strings.TrimSpace(string(edition)), string(EditionCPUI)) {
		return EditionCPUI
	}
	return EditionWails
}
