package headless

import (
	"context"
	"errors"
	"strings"
	"testing"
)

// The RPC wrapper must keep the updater's per-source URL and underlying
// transport cause instead of replacing them with a generic service_error.
func TestUpdaterServiceErrorKeepsDiagnostics(t *testing.T) {
	message := "https://cnb.cool/LONGHEIHEI/LinkPilot/-/git/raw/linkpilot-cpui-update-channel/latest.json: " +
		"无法读取更新 manifest：dial tcp: no such host；" +
		"https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/linkpilot-cpui-update-channel/latest.json: " +
		"无法读取更新 manifest：请求超时（context deadline exceeded）"
	rpcErr := (&Server{}).serviceError(context.Background(), errors.New(message), "updater")
	if rpcErr == nil {
		t.Fatal("missing RPC error")
	}
	if rpcErr.Code != CodeServiceError || rpcErr.Data["kind"] != "service_error" || rpcErr.Data["service"] != "updater" {
		t.Fatalf("unexpected RPC error envelope: %+v", rpcErr)
	}
	for _, want := range []string{
		"https://cnb.cool/LONGHEIHEI/LinkPilot/-/git/raw/linkpilot-cpui-update-channel/latest.json",
		"https://raw.githubusercontent.com/LONGHEIHEI/LinkPilot/linkpilot-cpui-update-channel/latest.json",
		"dial tcp: no such host",
		"请求超时",
	} {
		if !strings.Contains(rpcErr.Message, want) {
			t.Fatalf("RPC error lost %q: %s", want, rpcErr.Message)
		}
	}
}
