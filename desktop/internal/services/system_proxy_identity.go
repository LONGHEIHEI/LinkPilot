package services

import (
	"fmt"
	"regexp"
)

// linkpilotProxyServerPattern is intentionally strict: only the exact local
// endpoint format written by enableSystemProxy can be treated as LinkPilot
// owned without a matching restore marker.
var linkpilotProxyServerPattern = regexp.MustCompile(`^http=127\.0\.0\.1:[0-9]{1,5};https=127\.0\.0\.1:[0-9]{1,5};socks=127\.0\.0\.1:[0-9]{1,5}$`)

func linkpilotProxyServer(httpPort int, socksPort int) string {
	return fmt.Sprintf(
		"http=127.0.0.1:%d;https=127.0.0.1:%d;socks=127.0.0.1:%d",
		httpPort,
		httpPort,
		socksPort,
	)
}
