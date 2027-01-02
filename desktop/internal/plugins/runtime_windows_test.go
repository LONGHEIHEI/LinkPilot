//go:build windows

package plugins

import (
	"testing"
	"time"
)

func TestManagerWindowsJobMemoryLimit(t *testing.T) {
	manager := newTestManagerWithOptions(t, Options{MemoryLimitMB: 64})
	const id = "test.memory"
	options := testManifestOptions{ID: id, Mode: "memory", TimeoutMS: 10000}
	if _, err := manager.Install(writePluginZip(t, options)); err != nil {
		t.Fatalf("install: %v", err)
	}
	info, err := manager.Enable(id)
	if err != nil {
		t.Fatalf("enable: %v", err)
	}
	if info.PID == 0 {
		t.Fatalf("enable returned no pid: %+v", info)
	}
	if _, err := hookRules(t, manager, id); err == nil {
		t.Fatal("expected memory limit to terminate the plugin process")
	}
	waitForProcessExit(t, info.PID, 5*time.Second)
	after, err := manager.Get(id)
	if err != nil {
		t.Fatalf("get after OOM: %v", err)
	}
	if after.Status != "crashed" || after.PID != 0 || after.LastError == "" {
		t.Fatalf("OOM exit should be treated as a crash: %+v", after)
	}
}
