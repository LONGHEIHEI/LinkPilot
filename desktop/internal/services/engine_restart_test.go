package services

import (
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/engineclient"
)

func TestEngineRestartRejectsUnknownModeWithoutChangingSettings(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	settings := NewSettingsService()
	adapters := NewAdapterService(settings)
	before := settings.Get()
	service := &EngineService{
		settings: settings, adapters: adapters, client: engineclient.New(),
		lifecycleGate: make(chan struct{}, 1),
	}
	defer service.client.Close()

	if _, err := service.Restart("invalid"); err == nil {
		t.Fatal("Restart accepted an unknown mode")
	}
	after := settings.Get()
	if after.Mode != before.Mode || after.Weighted != before.Weighted ||
		after.Strategy != before.Strategy || after.DNSMode != before.DNSMode {
		t.Fatalf("invalid Restart changed settings: before=%+v after=%+v", before, after)
	}
}
