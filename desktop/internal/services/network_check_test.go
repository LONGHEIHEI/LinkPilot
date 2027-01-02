package services

import (
	"context"
	"encoding/json"
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

type networkTestEnv struct {
	service *NetworkCheckService
	now     time.Time

	settings    AppSettings
	runtime     NetworkRuntimeInspection
	tun         TunInspectSnapshot
	proxy       SystemProxyInspection
	localDoH    *LocalDoHStatus
	redact      func(string) string
	probeTCP    func(context.Context, string) error
	probeSystem func(context.Context) error

	inspectTunErr error
	recoverTunErr error

	restoreProxyErr error
	auditPath       string

	probeTargets    []string
	inspectTunCalls int
	recoverCalls    int
	restoreCalls    int
	probeSysCalls   int
}

func cleanTunInspectSnapshot() TunInspectSnapshot {
	return TunInspectSnapshot{
		Supported: true,
		Adapters:  []TunInspectAdapter{},
		Devices:   []TunInspectDevice{},
		Routes:    []TunInspectRoute{},
	}
}

func newNetworkTestEnv(t *testing.T) *networkTestEnv {
	t.Helper()
	env := &networkTestEnv{
		now:      time.Date(2026, 1, 2, 3, 4, 5, 0, time.UTC),
		settings: DefaultSettings(),
		runtime:  NetworkRuntimeInspection{Phase: "stopped"},
		tun:      cleanTunInspectSnapshot(),
		proxy: SystemProxyInspection{
			Supported:   true,
			MarkerState: "none",
		},
		auditPath: filepath.Join(t.TempDir(), "network-repair-audit.jsonl"),
	}
	env.service = env.build()
	return env
}

func (e *networkTestEnv) build() *NetworkCheckService {
	deps := networkCheckDeps{
		Now:      func() time.Time { return e.now },
		Platform: "test",
		Runtime:  func(context.Context) NetworkRuntimeInspection { return e.runtime },
		InspectTun: func(context.Context) (TunInspectSnapshot, error) {
			e.inspectTunCalls++
			return e.tun, e.inspectTunErr
		},
		RecoverTun: func(context.Context) (TunInspectSnapshot, error) {
			e.recoverCalls++
			if e.recoverTunErr != nil {
				return TunInspectSnapshot{}, e.recoverTunErr
			}
			e.tun = cleanTunInspectSnapshot()
			return e.tun, nil
		},
		InspectProxy: func() (SystemProxyInspection, error) {
			return e.proxy, nil
		},
		RestoreProxy: func(context.Context) error {
			e.restoreCalls++
			if e.restoreProxyErr != nil {
				return e.restoreProxyErr
			}
			e.proxy = SystemProxyInspection{Supported: true, MarkerState: "none"}
			return nil
		},
		ProbeTCP: func(ctx context.Context, address string) error {
			e.probeTargets = append(e.probeTargets, address)
			if e.probeTCP != nil {
				return e.probeTCP(ctx, address)
			}
			return nil
		},
		Settings: func() AppSettings { return e.settings },
		LocalDoHStatus: func() *LocalDoHStatus {
			return e.localDoH
		},
		AuditPath: e.auditPath,
		Redact: func(text string) string {
			if e.redact != nil {
				return e.redact(text)
			}
			return redactNetworkText(text)
		},
	}
	if e.probeSystem != nil {
		deps.ProbeSystem = func(ctx context.Context) error {
			e.probeSysCalls++
			return e.probeSystem(ctx)
		}
	}
	return &NetworkCheckService{deps: deps}
}

func (e *networkTestEnv) staleTun() {
	e.tun = TunInspectSnapshot{
		Supported: true,
		Owned:     true,
		Adapters: []TunInspectAdapter{{
			Name:           "LinkPilot-Tun",
			Description:    "sing-tun Tunnel",
			InterfaceIndex: 30,
			PNPDeviceID:    `SWD\Wintun\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}`,
		}},
		Devices: []TunInspectDevice{{
			InstanceID:   `SWD\Wintun\{19C986A0-7E72-14B0-A8E1-1FCCC7EAD2C1}`,
			FriendlyName: "sing-tun Tunnel",
		}},
		Routes: []TunInspectRoute{{
			DestinationPrefix: "0.0.0.0/0",
			AddressFamily:     2,
			InterfaceIndex:    30,
			InterfaceAlias:    "LinkPilot-Tun",
			NextHop:           "0.0.0.0",
			PolicyStore:       "ActiveStore",
		}},
		ActiveRouteCount: 1,
		HasDefaultRoute:  true,
	}
}

func (e *networkTestEnv) staleProxy() {
	e.proxy = SystemProxyInspection{
		Supported:     true,
		Enabled:       true,
		EndpointMatch: true,
		MarkerExists:  true,
		MarkerState:   "active",
		MarkerMatches: true,
		Owned:         true,
		Repairable:    true,
	}
}

func networkCheckByID(t *testing.T, diagnosis NetworkDiagnosis, id string) NetworkCheck {
	t.Helper()
	for _, check := range diagnosis.Checks {
		if check.ID == id {
			return check
		}
	}
	t.Fatalf("check %q missing from %#v", id, diagnosis.Checks)
	return NetworkCheck{}
}

func readRepairAudit(t *testing.T, path string) []networkRepairAuditEntry {
	t.Helper()
	data, err := os.ReadFile(path)
	if err != nil {
		t.Fatalf("read audit: %v", err)
	}
	lines := strings.Split(strings.TrimSpace(string(data)), "\n")
	entries := make([]networkRepairAuditEntry, 0, len(lines))
	for _, line := range lines {
		var entry networkRepairAuditEntry
		if err := json.Unmarshal([]byte(line), &entry); err != nil {
			t.Fatalf("decode audit line %q: %v", line, err)
		}
		entries = append(entries, entry)
	}
	return entries
}

func TestNetworkDiagnoseHealthyStaysReadOnly(t *testing.T) {
	env := newNetworkTestEnv(t)
	env.runtime = NetworkRuntimeInspection{Phase: "running", ProxyRunning: true, Connected: true}
	env.settings.LocalDoHEnabled = true
	env.settings.LocalDoHPort = LocalDoHDefaultPort
	env.localDoH = &LocalDoHStatus{
		Enabled: true,
		Running: true,
		Port:    LocalDoHDefaultPort,
		URL:     "https://private.invalid/secret-path",
	}
	env.service = env.build()

	diagnosis, err := env.service.Diagnose(context.Background(), "")
	if err != nil {
		t.Fatalf("diagnose: %v", err)
	}
	if diagnosis.Overall != NetworkStatusOK || diagnosis.Repairable ||
		len(diagnosis.AvailableRepairs) != 0 {
		t.Fatalf("healthy diagnosis = %+v", diagnosis)
	}
	if diagnosis.Scope != NetworkScopeAll || diagnosis.Platform != "test" ||
		diagnosis.GeneratedAt != "2026-01-02T03:04:05Z" {
		t.Fatalf("diagnosis metadata = %+v", diagnosis)
	}
	wantIDs := []string{
		NetworkCheckEngineRuntime,
		NetworkCheckTunOwnership,
		NetworkCheckProxyOwnership,
		NetworkCheckLocalDoH,
		NetworkCheckLoopback,
	}
	if len(diagnosis.Checks) != len(wantIDs) {
		t.Fatalf("checks = %#v", diagnosis.Checks)
	}
	for index, id := range wantIDs {
		if diagnosis.Checks[index].ID != id {
			t.Fatalf("check[%d] = %q, want %q", index, diagnosis.Checks[index].ID, id)
		}
		if diagnosis.Checks[index].Status != NetworkStatusOK {
			t.Fatalf("check %q status = %q", id, diagnosis.Checks[index].Status)
		}
	}
	if len(env.probeTargets) != 4 {
		t.Fatalf("TCP probes (local DoH health plus loopback endpoints) = %#v", env.probeTargets)
	}
	if env.inspectTunCalls != 1 || env.recoverCalls != 0 || env.restoreCalls != 0 {
		t.Fatalf(
			"read-only calls inspect=%d recover=%d restore=%d",
			env.inspectTunCalls,
			env.recoverCalls,
			env.restoreCalls,
		)
	}
	for _, check := range diagnosis.Checks {
		for _, detail := range append(append([]string{}, check.Details...), check.DetailsEN...) {
			if strings.Contains(detail, "private.invalid") ||
				strings.Contains(detail, "secret-path") {
				t.Fatalf("private DoH URL leaked into %q: %q", check.ID, detail)
			}
		}
	}
}

func TestNetworkDiagnoseStaleStateOffersOnlyOwnedRepairs(t *testing.T) {
	env := newNetworkTestEnv(t)
	env.staleTun()
	env.staleProxy()
	env.localDoH = &LocalDoHStatus{Enabled: false, Running: true, Port: 20999}
	env.service = env.build()

	diagnosis, err := env.service.Diagnose(context.Background(), "")
	if err != nil {
		t.Fatalf("diagnose: %v", err)
	}
	if diagnosis.Overall != NetworkStatusError || !diagnosis.Repairable {
		t.Fatalf("stale diagnosis = %+v", diagnosis)
	}
	wantRepairs := []string{NetworkActionTunCleanup, NetworkActionProxyRestore}
	if strings.Join(diagnosis.AvailableRepairs, ",") != strings.Join(wantRepairs, ",") {
		t.Fatalf("available repairs = %#v", diagnosis.AvailableRepairs)
	}
	tun := networkCheckByID(t, diagnosis, NetworkCheckTunOwnership)
	if !tun.Repairable || tun.RepairAction != NetworkActionTunCleanup ||
		tun.Info["has_default_route"] != true {
		t.Fatalf("tun check = %+v", tun)
	}
	if len(tun.Details) == 0 || !strings.Contains(strings.Join(tun.Details, "\n"), "默认路由") {
		t.Fatalf("tun details = %#v", tun.Details)
	}
	proxy := networkCheckByID(t, diagnosis, NetworkCheckProxyOwnership)
	if !proxy.Repairable || proxy.RepairAction != NetworkActionProxyRestore {
		t.Fatalf("proxy check = %+v", proxy)
	}
	dns := networkCheckByID(t, diagnosis, NetworkCheckLocalDoH)
	if dns.Status != NetworkStatusWarn {
		t.Fatalf("disabled local DoH with listener = %+v", dns)
	}
}

func TestNetworkDiagnoseUnrelatedAndUnconfirmedProxyNeverRepairable(t *testing.T) {
	cases := []struct {
		name   string
		proxy  SystemProxyInspection
		status string
	}{
		{
			name: "unrelated user proxy",
			proxy: SystemProxyInspection{
				Supported:   true,
				Enabled:     true,
				MarkerState: "none",
			},
			status: NetworkStatusOK,
		},
		{
			name: "linkpilot shaped without marker",
			proxy: SystemProxyInspection{
				Supported:     true,
				Enabled:       true,
				EndpointMatch: true,
				MarkerState:   "none",
			},
			status: NetworkStatusWarn,
		},
		{
			name: "corrupt marker without matching endpoint",
			proxy: SystemProxyInspection{
				Supported:    true,
				Enabled:      true,
				MarkerExists: true,
				MarkerState:  "corrupt",
			},
			status: NetworkStatusWarn,
		},
		{
			name: "invalid marker",
			proxy: SystemProxyInspection{
				Supported:    true,
				MarkerExists: true,
				MarkerState:  "invalid",
			},
			status: NetworkStatusWarn,
		},
		{
			name: "stale managed proxy while engine running",
			proxy: SystemProxyInspection{
				Supported:     true,
				Enabled:       true,
				EndpointMatch: true,
				MarkerExists:  true,
				MarkerState:   "active",
				MarkerMatches: true,
				Owned:         true,
				Repairable:    true,
			},
			status: NetworkStatusOK,
		},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			env := newNetworkTestEnv(t)
			env.proxy = test.proxy
			if test.name == "stale managed proxy while engine running" {
				env.runtime = NetworkRuntimeInspection{Phase: "running"}
			}
			env.service = env.build()
			diagnosis, err := env.service.Diagnose(context.Background(), NetworkScopeLocal)
			if err != nil {
				t.Fatalf("diagnose: %v", err)
			}
			check := networkCheckByID(t, diagnosis, NetworkCheckProxyOwnership)
			if check.Status != test.status || check.Repairable ||
				check.RepairAction != "" || diagnosis.Repairable {
				t.Fatalf("proxy check = %+v diagnosis repairs = %#v", check, diagnosis.AvailableRepairs)
			}
		})
	}
}

func TestNetworkDiagnoseTunOwnershipRules(t *testing.T) {
	cases := []struct {
		name       string
		runtime    NetworkRuntimeInspection
		tun        func(*networkTestEnv)
		status     string
		repairable bool
	}{
		{
			name:    "stale while engine stopped",
			runtime: NetworkRuntimeInspection{Phase: "stopped"},
			tun: func(env *networkTestEnv) {
				env.staleTun()
			},
			status:     NetworkStatusError,
			repairable: true,
		},
		{
			name:    "active while engine running",
			runtime: NetworkRuntimeInspection{Phase: "running", ProxyRunning: true},
			tun: func(env *networkTestEnv) {
				env.staleTun()
			},
			status: NetworkStatusOK,
		},
		{
			name:    "transitioning cannot confirm inactive",
			runtime: NetworkRuntimeInspection{Phase: "transitioning", Transitioning: true, Transition: "stopping"},
			tun: func(env *networkTestEnv) {
				env.staleTun()
			},
			status: NetworkStatusWarn,
		},
		{
			name:    "runtime probe error blocks repair",
			runtime: NetworkRuntimeInspection{Phase: "stopped", Error: "probe failed"},
			tun: func(env *networkTestEnv) {
				env.staleTun()
			},
			status: NetworkStatusWarn,
		},
		{
			name:    "unsupported platform skipped",
			runtime: NetworkRuntimeInspection{Phase: "stopped"},
			tun: func(env *networkTestEnv) {
				env.tun = TunInspectSnapshot{Supported: false}
			},
			status: NetworkStatusSkipped,
		},
		{
			name:    "inspection error",
			runtime: NetworkRuntimeInspection{Phase: "stopped"},
			tun: func(env *networkTestEnv) {
				env.inspectTunErr = errors.New("inventory failed")
			},
			status: NetworkStatusError,
		},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			env := newNetworkTestEnv(t)
			env.runtime = test.runtime
			test.tun(env)
			env.service = env.build()
			diagnosis, err := env.service.Diagnose(context.Background(), NetworkScopeLocal)
			if err != nil {
				t.Fatalf("diagnose: %v", err)
			}
			check := networkCheckByID(t, diagnosis, NetworkCheckTunOwnership)
			if check.Status != test.status || check.Repairable != test.repairable {
				t.Fatalf("tun check = %+v", check)
			}
			if test.repairable && check.RepairAction != NetworkActionTunCleanup {
				t.Fatalf("repair action = %q", check.RepairAction)
			}
		})
	}
}

func TestNetworkDiagnoseLocalDoHStates(t *testing.T) {
	cases := []struct {
		name     string
		settings func(*AppSettings)
		status   *LocalDoHStatus
		runtime  NetworkRuntimeInspection
		probeErr error
		want     string
	}{
		{
			name:     "disabled clean",
			settings: func(s *AppSettings) { s.LocalDoHEnabled = false },
			want:     NetworkStatusOK,
		},
		{
			name:     "disabled but still listening",
			settings: func(s *AppSettings) { s.LocalDoHEnabled = false },
			status:   &LocalDoHStatus{Running: true, Port: 20853},
			want:     NetworkStatusWarn,
		},
		{
			name:     "disabled with cleanup error",
			settings: func(s *AppSettings) { s.LocalDoHEnabled = false },
			status:   &LocalDoHStatus{Error: "cleanup failed"},
			want:     NetworkStatusWarn,
		},
		{
			name: "enabled and running on configured port",
			settings: func(s *AppSettings) {
				s.LocalDoHEnabled = true
				s.LocalDoHPort = 20853
			},
			status:  &LocalDoHStatus{Enabled: true, Running: true, Port: 20853},
			runtime: NetworkRuntimeInspection{Phase: "running"},
			want:    NetworkStatusOK,
		},
		{
			name: "enabled listener port mismatch",
			settings: func(s *AppSettings) {
				s.LocalDoHEnabled = true
				s.LocalDoHPort = 20853
			},
			status:  &LocalDoHStatus{Enabled: true, Running: true, Port: 21000},
			runtime: NetworkRuntimeInspection{Phase: "running"},
			want:    NetworkStatusWarn,
		},
		{
			name: "enabled while engine running but not listening",
			settings: func(s *AppSettings) {
				s.LocalDoHEnabled = true
				s.LocalDoHPort = 20853
			},
			runtime: NetworkRuntimeInspection{Phase: "running"},
			want:    NetworkStatusError,
		},
		{
			name: "enabled while service stopped",
			settings: func(s *AppSettings) {
				s.LocalDoHEnabled = true
				s.LocalDoHPort = 20853
			},
			want: NetworkStatusOK,
		},
		{
			name: "enabled listener while service inactive",
			settings: func(s *AppSettings) {
				s.LocalDoHEnabled = true
				s.LocalDoHPort = 20853
			},
			status: &LocalDoHStatus{Enabled: true, Running: true, Port: 20853},
			want:   NetworkStatusWarn,
		},
		{
			name: "enabled probe failure",
			settings: func(s *AppSettings) {
				s.LocalDoHEnabled = true
				s.LocalDoHPort = 20853
			},
			status:   &LocalDoHStatus{Enabled: true, Running: true, Port: 20853},
			runtime:  NetworkRuntimeInspection{Phase: "running"},
			probeErr: errors.New("connection refused"),
			want:     NetworkStatusError,
		},
		{
			name: "enabled previous error while stopped",
			settings: func(s *AppSettings) {
				s.LocalDoHEnabled = true
				s.LocalDoHPort = 20853
			},
			status: &LocalDoHStatus{Enabled: true, Error: "listen failed"},
			want:   NetworkStatusWarn,
		},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			env := newNetworkTestEnv(t)
			test.settings(&env.settings)
			env.localDoH = test.status
			env.runtime = test.runtime
			if env.runtime.Phase == "" {
				env.runtime.Phase = "stopped"
			}
			if test.probeErr != nil {
				env.probeTCP = func(context.Context, string) error { return test.probeErr }
			}
			env.service = env.build()
			diagnosis, err := env.service.Diagnose(context.Background(), NetworkScopeLocal)
			if err != nil {
				t.Fatalf("diagnose: %v", err)
			}
			check := networkCheckByID(t, diagnosis, NetworkCheckLocalDoH)
			if check.Status != test.want {
				t.Fatalf("local DoH check = %+v", check)
			}
			if !strings.Contains(strings.Join(check.Details, "\n"), "Chrome") {
				t.Fatalf("Chrome boundary note missing: %#v", check.Details)
			}
			if !strings.Contains(strings.Join(check.DetailsEN, "\n"), "Chrome") {
				t.Fatalf("English Chrome boundary note missing: %#v", check.DetailsEN)
			}
		})
	}
}

func TestNetworkDiagnoseDegradesPerCheckAndRespectsScopes(t *testing.T) {
	env := newNetworkTestEnv(t)
	env.runtime = NetworkRuntimeInspection{Phase: "unknown", Error: "runtime probe failed"}
	env.inspectTunErr = errors.New("tun inventory failed")
	env.proxy = SystemProxyInspection{}
	env.probeSystem = func(context.Context) error { return errors.New("offline") }
	env.service = env.build()

	diagnosis, err := env.service.Diagnose(context.Background(), " ALL ")
	if err != nil {
		t.Fatalf("diagnose: %v", err)
	}
	if diagnosis.Scope != NetworkScopeAll || diagnosis.Overall != NetworkStatusError {
		t.Fatalf("degraded diagnosis = %+v", diagnosis)
	}
	if networkCheckByID(t, diagnosis, NetworkCheckEngineRuntime).Status != NetworkStatusError {
		t.Fatalf("runtime error not reported: %+v", diagnosis.Checks)
	}
	if networkCheckByID(t, diagnosis, NetworkCheckTunOwnership).Status != NetworkStatusError {
		t.Fatalf("tun error not reported: %+v", diagnosis.Checks)
	}
	system := networkCheckByID(t, diagnosis, NetworkCheckSystem)
	if system.Status != NetworkStatusWarn || !strings.Contains(strings.Join(system.Details, " "), "offline") {
		t.Fatalf("system connectivity check = %+v", system)
	}
	if env.probeSysCalls != 1 {
		t.Fatalf("system probe calls = %d", env.probeSysCalls)
	}

	env.probeSysCalls = 0
	local, err := env.service.Diagnose(context.Background(), NetworkScopeLocal)
	if err != nil {
		t.Fatalf("local diagnose: %v", err)
	}
	if local.Scope != NetworkScopeLocal || len(local.Checks) != 4 || env.probeSysCalls != 0 {
		t.Fatalf("local diagnosis = %+v system calls = %d", local, env.probeSysCalls)
	}
	for _, check := range local.Checks {
		if check.ID == NetworkCheckLoopback || check.ID == NetworkCheckSystem {
			t.Fatalf("connectivity check leaked into local scope: %+v", check)
		}
	}

	connectivity, err := env.service.Diagnose(context.Background(), NetworkScopeConnectivity)
	if err != nil {
		t.Fatalf("connectivity diagnose: %v", err)
	}
	if connectivity.Scope != NetworkScopeConnectivity || len(connectivity.Checks) != 2 ||
		connectivity.Checks[0].ID != NetworkCheckLoopback ||
		connectivity.Checks[1].ID != NetworkCheckSystem {
		t.Fatalf("connectivity diagnosis = %+v", connectivity)
	}

	if _, err := env.service.Diagnose(context.Background(), "everything"); err == nil {
		t.Fatal("invalid scope accepted")
	}
	canceled, cancel := context.WithCancel(context.Background())
	cancel()
	if _, err := env.service.Diagnose(canceled, NetworkScopeAll); err == nil {
		t.Fatal("canceled diagnose succeeded")
	}
}

func TestNetworkDiagnoseProxyInspectionErrorIsRedacted(t *testing.T) {
	env := newNetworkTestEnv(t)
	env.redact = func(text string) string {
		return strings.ReplaceAll(text, "secret-token", "[REDACTED]")
	}
	env.service = &NetworkCheckService{deps: env.build().deps}
	env.service.deps.InspectProxy = func() (SystemProxyInspection, error) {
		return SystemProxyInspection{}, errors.New("registry access failed secret-token")
	}
	diagnosis, err := env.service.Diagnose(context.Background(), NetworkScopeLocal)
	if err != nil {
		t.Fatalf("diagnose: %v", err)
	}
	check := networkCheckByID(t, diagnosis, NetworkCheckProxyOwnership)
	if check.Status != NetworkStatusError {
		t.Fatalf("proxy check = %+v", check)
	}
	joined := strings.Join(append(append([]string{}, check.Details...), check.DetailsEN...), " ")
	if strings.Contains(joined, "secret-token") || !strings.Contains(joined, "[REDACTED]") {
		t.Fatalf("proxy error not redacted: %q", joined)
	}
}

func TestNetworkRepairValidation(t *testing.T) {
	ordered, err := ValidateNetworkRepairParams(nil, true, false)
	if err != nil {
		t.Fatalf("default allowlist: %v", err)
	}
	if strings.Join(ordered, ",") != strings.Join(networkRepairAllowlist, ",") {
		t.Fatalf("default actions = %#v", ordered)
	}
	ordered, err = ValidateNetworkRepairParams(
		[]string{" system_proxy.restore ", "tun.cleanup_stale"},
		true,
		false,
	)
	if err != nil || strings.Join(ordered, ",") != "tun.cleanup_stale,system_proxy.restore" {
		t.Fatalf("ordered actions = %#v err=%v", ordered, err)
	}
	if _, err := ValidateNetworkRepairParams(
		[]string{"tun.cleanup_stale"},
		false,
		true,
	); err != nil {
		t.Fatalf("dry run must not require confirmation: %v", err)
	}
	invalid := []struct {
		name    string
		actions []string
		confirm bool
		dryRun  bool
	}{
		{name: "missing confirmation", actions: []string{"tun.cleanup_stale"}},
		{name: "empty action", actions: []string{" "}, confirm: true},
		{name: "unknown action", actions: []string{"shell.exec"}, confirm: true},
		{name: "duplicate action", actions: []string{"tun.cleanup_stale", " tun.cleanup_stale "}, confirm: true},
		{name: "duplicate default action with unknown", actions: []string{"tun.cleanup_stale", "other"}, confirm: true},
	}
	for _, test := range invalid {
		t.Run(test.name, func(t *testing.T) {
			if _, err := ValidateNetworkRepairParams(test.actions, test.confirm, test.dryRun); !errors.Is(err, ErrNetworkRepairInvalidParams) {
				t.Fatalf("error = %v", err)
			}
		})
	}

	env := newNetworkTestEnv(t)
	env.service = env.build()
	if _, err := env.service.Repair(context.Background(), NetworkRepairParams{Actions: []string{"shell.exec"}, Confirm: true}); !errors.Is(err, ErrNetworkRepairInvalidParams) {
		t.Fatalf("repair invalid error = %v", err)
	}
	if env.inspectTunCalls != 0 || env.recoverCalls != 0 || env.restoreCalls != 0 {
		t.Fatalf("invalid repair touched probes: %+v", env)
	}
}

func TestNetworkRepairDryRunExecuteAndIdempotentSecondRun(t *testing.T) {
	env := newNetworkTestEnv(t)
	env.staleTun()
	env.staleProxy()
	env.service = env.build()
	ctx := context.Background()

	dry, err := env.service.Repair(ctx, NetworkRepairParams{DryRun: true})
	if err != nil {
		t.Fatalf("dry run: %v", err)
	}
	if !dry.OK || !dry.DryRun || dry.Confirmed || !dry.AuditLogged ||
		strings.Join(dry.PlannedActions, ",") != "tun.cleanup_stale,system_proxy.restore" ||
		len(dry.Results) != 2 {
		t.Fatalf("dry run result = %+v", dry)
	}
	for _, action := range dry.Results {
		if action.Status != "planned" {
			t.Fatalf("dry run action = %+v", action)
		}
	}
	if env.recoverCalls != 0 || env.restoreCalls != 0 {
		t.Fatal("dry run modified state")
	}
	if !dry.Diagnosis.Repairable || dry.Diagnosis.Overall != NetworkStatusError {
		t.Fatalf("dry run diagnosis = %+v", dry.Diagnosis)
	}

	executed, err := env.service.Repair(ctx, NetworkRepairParams{Confirm: true})
	if err != nil {
		t.Fatalf("repair: %v", err)
	}
	if !executed.OK || executed.DryRun || !executed.Confirmed || !executed.AuditLogged ||
		len(executed.PlannedActions) != 2 || len(executed.Results) != 2 {
		t.Fatalf("repair result = %+v", executed)
	}
	for _, action := range executed.Results {
		if action.Status != "completed" || action.Error != "" {
			t.Fatalf("repair action = %+v", action)
		}
	}
	if executed.Diagnosis.Overall != NetworkStatusOK || executed.Diagnosis.Repairable ||
		len(executed.Diagnosis.AvailableRepairs) != 0 {
		t.Fatalf("refreshed diagnosis = %+v", executed.Diagnosis)
	}
	if env.recoverCalls != 1 || env.restoreCalls != 1 {
		t.Fatalf("repair calls recover=%d restore=%d", env.recoverCalls, env.restoreCalls)
	}

	second, err := env.service.Repair(ctx, NetworkRepairParams{Confirm: true})
	if err != nil {
		t.Fatalf("second repair: %v", err)
	}
	if !second.OK || len(second.PlannedActions) != 0 || len(second.Results) != 2 {
		t.Fatalf("second repair = %+v", second)
	}
	for _, action := range second.Results {
		if action.Status != "skipped" {
			t.Fatalf("second repair action = %+v", action)
		}
	}
	if env.recoverCalls != 1 || env.restoreCalls != 1 {
		t.Fatal("idempotent second repair executed again")
	}
	if second.Diagnosis.Overall != NetworkStatusOK || second.Diagnosis.Repairable {
		t.Fatalf("second diagnosis = %+v", second.Diagnosis)
	}

	entries := readRepairAudit(t, env.auditPath)
	if len(entries) != 3 {
		t.Fatalf("audit entries = %d: %#v", len(entries), entries)
	}
	if !entries[0].DryRun || entries[0].Confirmed ||
		len(entries[0].PlannedActions) != 2 || entries[0].Results[0].Status != "planned" {
		t.Fatalf("dry audit entry = %+v", entries[0])
	}
	if entries[1].DryRun || !entries[1].Confirmed || !entries[1].OK ||
		entries[1].Results[0].Status != "completed" ||
		entries[1].DiagnosisOverall != NetworkStatusOK {
		t.Fatalf("executed audit entry = %+v", entries[1])
	}
	if len(entries[2].PlannedActions) != 0 || entries[2].Results[0].Status != "skipped" {
		t.Fatalf("second audit entry = %+v", entries[2])
	}
	if _, err := os.Stat(env.auditPath); err != nil {
		t.Fatalf("stat audit: %v", err)
	}
}

func TestNetworkRepairPartialFailureContinuesAndRedacts(t *testing.T) {
	env := newNetworkTestEnv(t)
	env.staleTun()
	env.staleProxy()
	env.redact = func(text string) string {
		text = strings.ReplaceAll(text, "secret-token", "[REDACTED]")
		return strings.ReplaceAll(text, "https://alice@private.invalid/path", "https://[REDACTED]@private.invalid/path")
	}
	env.recoverTunErr = errors.New("cleanup failed with secret-token at https://alice@private.invalid/path")
	env.service = env.build()

	result, err := env.service.Repair(context.Background(), NetworkRepairParams{Confirm: true})
	if err != nil {
		t.Fatalf("repair: %v", err)
	}
	if result.OK || !result.AuditLogged {
		t.Fatalf("partial failure result = %+v", result)
	}
	if strings.Join(result.PlannedActions, ",") != "tun.cleanup_stale,system_proxy.restore" ||
		len(result.Results) != 2 {
		t.Fatalf("partial failure plan = %+v", result)
	}
	tunResult := result.Results[0]
	if tunResult.ID != NetworkActionTunCleanup || tunResult.Status != "failed" ||
		tunResult.Error == "" {
		t.Fatalf("tun failure = %+v", tunResult)
	}
	if env.restoreCalls != 1 || result.Results[1].Status != "completed" {
		t.Fatalf("independent safe action did not continue: %+v calls=%d", result.Results[1], env.restoreCalls)
	}
	combined := tunResult.Error + " " + result.Error + " " + result.ErrorEN + " " + tunResult.MessageEN
	if strings.Contains(combined, "secret-token") || strings.Contains(combined, "alice@") {
		t.Fatalf("secret leaked into repair result: %q", combined)
	}
	if !strings.Contains(tunResult.Error, "[REDACTED]") ||
		!strings.Contains(result.Error, NetworkActionTunCleanup) ||
		!strings.Contains(result.ErrorEN, NetworkActionTunCleanup) {
		t.Fatalf("failure detail missing: %q / %q / %q", tunResult.Error, result.Error, result.ErrorEN)
	}
	tun := networkCheckByID(t, result.Diagnosis, NetworkCheckTunOwnership)
	proxy := networkCheckByID(t, result.Diagnosis, NetworkCheckProxyOwnership)
	if !tun.Repairable || tun.Status != NetworkStatusError {
		t.Fatalf("post-failure diagnosis lost tun issue: %+v", tun)
	}
	if proxy.Repairable || proxy.Status != NetworkStatusOK {
		t.Fatalf("post-failure diagnosis did not reflect proxy fix: %+v", proxy)
	}
	data, err := os.ReadFile(env.auditPath)
	if err != nil {
		t.Fatalf("read audit: %v", err)
	}
	if strings.Contains(string(data), "secret-token") || strings.Contains(string(data), "alice@") {
		t.Fatalf("secret leaked into audit log: %s", data)
	}
	entries := readRepairAudit(t, env.auditPath)
	if len(entries) != 1 || entries[0].OK || entries[0].Results[0].Status != "failed" ||
		entries[0].Results[1].Status != "completed" {
		t.Fatalf("partial failure audit = %+v", entries)
	}
}

func TestNetworkRepairAuditFailureReportsFailure(t *testing.T) {
	env := newNetworkTestEnv(t)
	parentFile := filepath.Join(t.TempDir(), "not-a-directory")
	if err := os.WriteFile(parentFile, []byte("x"), 0o600); err != nil {
		t.Fatal(err)
	}
	env.auditPath = filepath.Join(parentFile, "audit.jsonl")
	env.service = env.build()

	result, err := env.service.Repair(context.Background(), NetworkRepairParams{
		Actions: []string{NetworkActionTunCleanup},
		Confirm: true,
	})
	if err != nil {
		t.Fatalf("repair: %v", err)
	}
	if result.OK || result.AuditLogged || result.Error == "" || result.ErrorEN == "" {
		t.Fatalf("audit failure result = %+v", result)
	}
	if strings.Join(result.PlannedActions, ",") != "" {
		t.Fatalf("healthy action should be skipped: %+v", result)
	}
	if len(result.Results) != 1 || result.Results[0].Status != "skipped" {
		t.Fatalf("skipped result = %+v", result.Results)
	}
}

func TestRedactNetworkTextRemovesPathsCredentialsAndBoundsLength(t *testing.T) {
	secretDir := filepath.Join(t.TempDir(), "private-config-dir")
	t.Setenv("LINKPILOT_DATA_DIR", secretDir)
	password := "pw" + "123"
	text := "failed " + filepath.Join(secretDir, "settings.json") +
		" via http://user:" + password + "@example.invalid/path?token=abc " + strings.Repeat("x", 700)
	redacted := redactNetworkText(text)
	if strings.Contains(redacted, secretDir) || strings.Contains(redacted, password+"@") {
		t.Fatalf("redacted text leaked: %q", redacted)
	}
	if !strings.Contains(redacted, "%LINKPILOT_DATA%") ||
		!strings.Contains(redacted, "http://[REDACTED]@example.invalid") {
		t.Fatalf("redaction markers missing: %q", redacted)
	}
	if len([]rune(redacted)) > 601 {
		t.Fatalf("redacted text not bounded: %d runes", len([]rune(redacted)))
	}
}

func TestNetworkEngineStatusHelpers(t *testing.T) {
	cases := []struct {
		name     string
		runtime  NetworkRuntimeInspection
		running  bool
		inactive bool
	}{
		{name: "stopped", runtime: NetworkRuntimeInspection{Phase: "stopped"}, inactive: true},
		{name: "failed", runtime: NetworkRuntimeInspection{Phase: "failed"}, inactive: true},
		{name: "running", runtime: NetworkRuntimeInspection{Phase: "running"}, running: true},
		{name: "degraded", runtime: NetworkRuntimeInspection{Phase: "degraded"}, running: true},
		{name: "transitioning", runtime: NetworkRuntimeInspection{Phase: "starting", Transitioning: true}},
		{name: "probe error", runtime: NetworkRuntimeInspection{Phase: "stopped", Error: "boom"}},
		{name: "proxy running blocks inactivity", runtime: NetworkRuntimeInspection{Phase: "stopped", ProxyRunning: true}},
	}
	for _, test := range cases {
		t.Run(test.name, func(t *testing.T) {
			if got := networkEngineClearlyInactive(test.runtime); got != test.inactive {
				t.Fatalf("inactive = %v, want %v", got, test.inactive)
			}
			if got := networkEngineRunning(test.runtime); got != test.running {
				t.Fatalf("running = %v, want %v", got, test.running)
			}
		})
	}
}
