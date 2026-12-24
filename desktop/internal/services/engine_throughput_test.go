package services

import (
	"encoding/json"
	"testing"
	"time"
)

func TestThroughputSharedSamplingWindow(t *testing.T) {
	start := time.Unix(1000, 0)
	sample := func(ms, down int64) telemetryResult {
		v := telemetryResult{StartedAt: start, SampledAt: start.Add(time.Duration(ms) * time.Millisecond)}
		v.Total.BytesDown, v.Total.BytesUp = down, down/2
		v.Adapters = []adapterTelemetry{{Name: "Ethernet", BytesDown: down, BytesUp: down / 2}}
		return v
	}
	var last telemetrySample
	for _, step := range []struct {
		ms, down int64
		want     float64
	}{
		{0, 10000, 0}, // Existing session traffic is not a speed sample.
		{800, 18000, 10000},
		{801, 18000, 10000}, // Another reader must not replace the baseline.
		{802, 20000, 10000}, // A relay buffer burst must not become a spike.
		{800, 18000, 10000}, // Duplicate response.
		{400, 14000, 10000}, // Out-of-order response.
		{1600, 26000, 10000},
		{2400, 26000, 0},     // Idle traffic returns to zero in the next window.
		{3400, 36000, 10000}, // Use actual elapsed time, not the poll interval.
	} {
		last.update(sample(step.ms, step.down))
		if last.downloadBPS != step.want || last.uploadBPS != step.want/2 ||
			last.adapterRates["Ethernet"] != [2]float64{step.want, step.want / 2} {
			t.Fatalf("at %d ms: total=%v/%v adapter=%v, want %v/%v", step.ms,
				last.downloadBPS, last.uploadBPS, last.adapterRates["Ethernet"], step.want, step.want/2)
		}
	}
}

func TestThroughputResetsBaseline(t *testing.T) {
	start := time.Unix(1000, 0)
	for _, reason := range []string{"restart", "counter reset", "long gap", "adapter reset"} {
		t.Run(reason, func(t *testing.T) {
			last := telemetrySample{
				startedAt: start, at: start.Add(time.Second), down: 1000, up: 500,
				adapters:    map[string][2]int64{"Ethernet": {1000, 500}},
				downloadBPS: 1000, uploadBPS: 500,
			}
			next := telemetryResult{StartedAt: start, SampledAt: start.Add(2 * time.Second)}
			next.Total.BytesDown, next.Total.BytesUp = 2000, 1000
			next.Adapters = []adapterTelemetry{{Name: "Ethernet", BytesDown: 2000, BytesUp: 1000}}
			switch reason {
			case "restart":
				next.StartedAt = start.Add(1500 * time.Millisecond)
			case "counter reset":
				next.Total.BytesDown, next.Total.BytesUp = 100, 50
			case "long gap":
				next.SampledAt = start.Add(time.Minute)
			case "adapter reset":
				next.Adapters[0].BytesDown, next.Adapters[0].BytesUp = 100, 50
			}
			last.update(next)
			if reason != "adapter reset" && (last.downloadBPS != 0 || last.uploadBPS != 0) {
				t.Fatalf("invalid interval produced rates: %+v", last)
			}
			if last.adapterRates["Ethernet"] != [2]float64{} {
				t.Fatalf("invalid adapter interval produced rates: %+v", last.adapterRates)
			}
			next.SampledAt = next.SampledAt.Add(time.Second)
			next.Total.BytesDown += 4000
			next.Total.BytesUp += 2000
			next.Adapters[0].BytesDown += 4000
			next.Adapters[0].BytesUp += 2000
			last.update(next)
			if last.downloadBPS != 4000 || last.uploadBPS != 2000 || last.adapterRates["Ethernet"] != [2]float64{4000, 2000} {
				t.Fatalf("measurement did not recover: %+v", last)
			}
		})
	}
}

func throughputAdapterSample(ms int, started time.Time, adapters ...adapterTelemetry) telemetryResult {
	at := time.Unix(1000, 0).Add(time.Duration(ms) * time.Millisecond)
	result := telemetryResult{StartedAt: started, SampledAt: at, Adapters: adapters}
	for _, adapter := range adapters {
		result.Total.BytesDown += adapter.BytesDown
		result.Total.BytesUp += adapter.BytesUp
	}
	return result
}

func TestAdapterRuntimesTrackEachAdapterIndependently(t *testing.T) {
	started := time.Unix(1000, 0)
	ethernet := func(down, up int64) adapterTelemetry {
		return adapterTelemetry{Name: "Ethernet", BytesDown: down, BytesUp: up, Connections: 1, HealthState: "healthy"}
	}
	wifi := func(down, up int64) adapterTelemetry {
		return adapterTelemetry{Name: "Wi-Fi", BytesDown: down, BytesUp: up, HealthState: "healthy"}
	}
	tailscale := func(down, up int64) adapterTelemetry {
		return adapterTelemetry{Name: "Tailscale", BytesDown: down, BytesUp: up, HealthState: "healthy"}
	}
	byID := func(runtimes []AdapterRuntime) map[string]AdapterRuntime {
		result := make(map[string]AdapterRuntime, len(runtimes))
		for _, runtime := range runtimes {
			result[runtime.ID] = runtime
		}
		return result
	}
	assertRates := func(t *testing.T, last telemetrySample, adapters []adapterTelemetry, want map[string][3]float64) {
		t.Helper()
		runtimes := byID(adapterRuntimes(adapters, last))
		if len(runtimes) != len(adapters) {
			t.Fatalf("runtime count = %d, want %d", len(runtimes), len(adapters))
		}
		for id, expected := range want {
			runtime, ok := runtimes[id]
			if !ok {
				t.Fatalf("missing adapter runtime %q", id)
			}
			available := expected[2] != 0
			if runtime.RateAvailable != available || runtime.DownloadBPS != expected[0] || runtime.UploadBPS != expected[1] {
				t.Fatalf("%s runtime = %+v, want rates=%v/%v available=%v", id, runtime, expected[0], expected[1], available)
			}
		}
	}

	var last telemetrySample
	first := throughputAdapterSample(0, started, ethernet(1000, 500), wifi(800, 300))
	// Before the first sample is recorded no adapter has a valid rate window.
	assertRates(t, last, first.Adapters, map[string][3]float64{
		"Ethernet": {0, 0, 0}, "Wi-Fi": {0, 0, 0},
	})
	last.update(first)
	// First samples only establish the baseline even after update.
	assertRates(t, last, first.Adapters, map[string][3]float64{
		"Ethernet": {0, 0, 0}, "Wi-Fi": {0, 0, 0},
	})

	second := throughputAdapterSample(1000, started, ethernet(2000, 1000), wifi(800, 300))
	last.update(second)
	// Idle Wi-Fi has a valid zero rate while Ethernet moves independently.
	assertRates(t, last, second.Adapters, map[string][3]float64{
		"Ethernet": {1000, 500, 1}, "Wi-Fi": {0, 0, 1},
	})

	third := throughputAdapterSample(2000, started, ethernet(2000, 1000), wifi(2800, 1300), tailscale(400, 200))
	last.update(third)
	// A newly seen adapter has no baseline window yet; existing idle Ethernet
	// still reports a real zero.
	assertRates(t, last, third.Adapters, map[string][3]float64{
		"Ethernet": {0, 0, 1}, "Wi-Fi": {2000, 1000, 1}, "Tailscale": {0, 0, 0},
	})

	fourth := throughputAdapterSample(3000, started, ethernet(100, 50), wifi(5800, 3300), tailscale(800, 400))
	last.update(fourth)
	// One adapter counter reset invalidates only that adapter's rate; the
	// other adapters keep independent rates and recover on the next window.
	assertRates(t, last, fourth.Adapters, map[string][3]float64{
		"Ethernet": {0, 0, 0}, "Wi-Fi": {3000, 2000, 1}, "Tailscale": {400, 200, 1},
	})

	fifth := throughputAdapterSample(4000, started, ethernet(1100, 550), wifi(5800, 3300), tailscale(800, 400))
	last.update(fifth)
	assertRates(t, last, fifth.Adapters, map[string][3]float64{
		"Ethernet": {1000, 500, 1}, "Wi-Fi": {0, 0, 1}, "Tailscale": {0, 0, 1},
	})

	t.Run("engine restart", func(t *testing.T) {
		restarted := throughputAdapterSample(5000, started.Add(4500*time.Millisecond), ethernet(2000, 1000), wifi(7000, 4000))
		last.update(restarted)
		assertRates(t, last, restarted.Adapters, map[string][3]float64{
			"Ethernet": {0, 0, 0}, "Wi-Fi": {0, 0, 0},
		})
	})

	t.Run("stopped snapshot", func(t *testing.T) {
		stopped := throughputAdapterSample(6000, started, ethernet(3000, 1500))
		assertRates(t, telemetrySample{}, stopped.Adapters, map[string][3]float64{
			"Ethernet": {0, 0, 0},
		})
	})
}

func TestAdapterRuntimeWireFields(t *testing.T) {
	runtime := AdapterRuntime{
		ID: "Ethernet", DownloadBPS: 4096, UploadBPS: 1024, RateAvailable: true,
		Connections: 2, BytesDown: 8192, BytesUp: 2048, HealthState: "healthy",
	}
	data, err := json.Marshal(runtime)
	if err != nil {
		t.Fatal(err)
	}
	var decoded map[string]any
	if err := json.Unmarshal(data, &decoded); err != nil {
		t.Fatal(err)
	}
	for _, key := range []string{"id", "download_bps", "upload_bps", "rate_available", "connections", "bytes_down", "bytes_up", "health_state"} {
		if _, ok := decoded[key]; !ok {
			t.Fatalf("adapter runtime wire payload missing %q: %s", key, data)
		}
	}
	if decoded["rate_available"] != true || decoded["download_bps"] != float64(4096) || decoded["upload_bps"] != float64(1024) {
		t.Fatalf("unexpected adapter runtime wire values: %s", data)
	}
}
