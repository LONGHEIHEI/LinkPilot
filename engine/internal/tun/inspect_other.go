//go:build !windows

package tun

import "context"

func inspectPlatform(context.Context) (InspectResult, error) {
	return newInspectResult(false), nil
}
