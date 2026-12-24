package services

import "time"

// Share a measurement window across status readers. Closely spaced requests
// must not consume the baseline and amplify individual relay buffer writes.
const minimumThroughputInterval = 500 * time.Millisecond

// update is called with EngineService.mu held.
func (s *telemetrySample) update(next telemetryResult) {
	if next.SampledAt.IsZero() {
		return
	}
	if !s.at.IsZero() && (next.StartedAt.Before(s.startedAt) ||
		(next.StartedAt.Equal(s.startedAt) && !next.SampledAt.After(s.at))) {
		return
	}
	elapsed := next.SampledAt.Sub(s.at)
	valid := !s.at.IsZero() && next.StartedAt.Equal(s.startedAt) &&
		elapsed > 0 && elapsed < 30*time.Second &&
		next.Total.BytesDown >= s.down && next.Total.BytesUp >= s.up
	if valid && elapsed < minimumThroughputInterval {
		return
	}
	current := telemetrySample{
		startedAt: next.StartedAt, at: next.SampledAt,
		down: next.Total.BytesDown, up: next.Total.BytesUp,
		adapters:     make(map[string][2]int64, len(next.Adapters)),
		adapterRates: make(map[string][2]float64, len(next.Adapters)),
	}
	if valid {
		current.downloadBPS = float64(next.Total.BytesDown-s.down) / elapsed.Seconds()
		current.uploadBPS = float64(next.Total.BytesUp-s.up) / elapsed.Seconds()
	}
	for _, adapter := range next.Adapters {
		if previous, ok := s.adapters[adapter.Name]; ok && valid &&
			adapter.BytesDown >= previous[0] && adapter.BytesUp >= previous[1] {
			current.adapterRates[adapter.Name] = [2]float64{
				float64(adapter.BytesDown-previous[0]) / elapsed.Seconds(),
				float64(adapter.BytesUp-previous[1]) / elapsed.Seconds(),
			}
		}
		current.adapters[adapter.Name] = [2]int64{adapter.BytesDown, adapter.BytesUp}
	}
	*s = current
}

// adapterRuntimes maps engine telemetry adapters together with the sampled
// per-adapter rates. RateAvailable is only true when the sampler produced a
// valid window for that adapter: an idle adapter then has a real zero rate,
// while a first sample, reset/restart or stopped snapshot has none.
func adapterRuntimes(adapters []adapterTelemetry, last telemetrySample) []AdapterRuntime {
	if len(adapters) == 0 {
		return nil
	}
	result := make([]AdapterRuntime, 0, len(adapters))
	for _, item := range adapters {
		runtime := AdapterRuntime{
			ID: item.Name, Connections: item.Connections, BytesDown: item.BytesDown,
			BytesUp: item.BytesUp, HealthState: item.HealthState,
			IPv4Health: item.IPv4Health, IPv6Health: item.IPv6Health,
		}
		if rates, ok := last.adapterRates[item.Name]; ok {
			runtime.DownloadBPS, runtime.UploadBPS = rates[0], rates[1]
			runtime.RateAvailable = true
		}
		result = append(result, runtime)
	}
	return result
}
