//go:build !windows

package engineclient

import (
	"context"
	"errors"
)

type serviceOnlyLauncher struct{}

func (serviceOnlyLauncher) Launch(context.Context, string) (*coreSession, error) {
	return nil, errors.New("LinkPilot Core Service 仅支持 Windows")
}
