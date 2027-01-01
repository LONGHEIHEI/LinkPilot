package tun

import "context"

// Recover removes LinkPilot-owned TUN state left behind by an interrupted
// session: all active and persistent routes on the owned LinkPilot-Tun
// adapter, the adapter itself, and its associated Wintun PnP device. Ownership
// requires the LinkPilot-Tun adapter name plus a Wintun instance identity, so
// unrelated VPN adapters and foreign devices are left untouched.
func Recover(ctx context.Context) error {
	return cleanupPlatform(ctx)
}
