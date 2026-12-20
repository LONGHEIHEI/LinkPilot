//go:build windows

package main

import (
	"errors"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/engine/internal/fileintegrity"
	"golang.org/x/sys/windows"
	"golang.org/x/sys/windows/registry"
)

func TestBuildCoreServicePolicyPinsInstalledDesktopAndSidecar(t *testing.T) {
	temporaryRoot := t.TempDir()
	installRoot := filepath.Join(temporaryRoot, "D-Apps", "LinkPilot")
	binDirectory := filepath.Join(temporaryRoot, "ProgramData", "LinkPilot", "Core", "bin")
	if err := os.MkdirAll(binDirectory, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(installRoot, 0o700); err != nil {
		t.Fatal(err)
	}
	enginePath := filepath.Join(binDirectory, "linkpilot-engine.exe")
	desktopPath := filepath.Join(installRoot, "linkpilot.exe")
	tunPath := filepath.Join(binDirectory, "sing-box.exe")
	for path, contents := range map[string]string{
		enginePath:  "engine",
		desktopPath: "desktop",
		tunPath:     "sidecar",
	} {
		if err := os.WriteFile(path, []byte(contents), 0o600); err != nil {
			t.Fatal(err)
		}
	}

	policy, err := buildCoreServicePolicy(enginePath, desktopPath)
	if err != nil {
		t.Fatal(err)
	}
	// 临时目录可能包含 8.3 短名（如 ADMINI~1），而策略路径经
	// GetFinalPathNameByHandle 规范化为长名，期望值必须同样规范化。
	expectedDesktop, err := canonicalRegularFile(desktopPath, "expected desktop executable")
	if err != nil {
		t.Fatal(err)
	}
	expectedTun, err := canonicalRegularFile(tunPath, "expected sing-box executable")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.EqualFold(policy.DesktopPath, expectedDesktop) ||
		!strings.EqualFold(policy.ClientPath, expectedDesktop) ||
		!strings.EqualFold(policy.TunExecutable, expectedTun) {
		t.Fatalf("unexpected policy paths: %#v", policy)
	}
	if err := fileintegrity.VerifySHA256(policy.DesktopPath, policy.DesktopSHA256); err != nil {
		t.Fatalf("desktop pin: %v", err)
	}
	if err := fileintegrity.VerifySHA256(policy.ClientPath, policy.ClientSHA256); err != nil {
		t.Fatalf("client pin: %v", err)
	}
	if err := fileintegrity.VerifySHA256(policy.TunExecutable, policy.TunExecutableSHA256); err != nil {
		t.Fatalf("sidecar pin: %v", err)
	}
}

func TestBuildCoreServicePolicyPinsCPUIUiAndSiblingBackend(t *testing.T) {
	temporaryRoot := t.TempDir()
	installRoot := filepath.Join(temporaryRoot, "D-Apps", "LinkPilot")
	binDirectory := filepath.Join(temporaryRoot, "ProgramData", "LinkPilot", "Core", "bin")
	if err := os.MkdirAll(binDirectory, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(installRoot, 0o700); err != nil {
		t.Fatal(err)
	}
	enginePath := filepath.Join(binDirectory, "linkpilot-engine.exe")
	uiPath := filepath.Join(installRoot, "linkpilot-ui.exe")
	backendPath := filepath.Join(installRoot, "linkpilot-backend.exe")
	tunPath := filepath.Join(binDirectory, "sing-box.exe")
	for path, contents := range map[string]string{
		enginePath:  "engine",
		uiPath:      "cpui-ui",
		backendPath: "cpui-backend",
		tunPath:     "sidecar",
	} {
		if err := os.WriteFile(path, []byte(contents), 0o600); err != nil {
			t.Fatal(err)
		}
	}

	policy, err := buildCoreServicePolicy(enginePath, uiPath)
	if err != nil {
		t.Fatal(err)
	}
	expectedUI, err := canonicalRegularFile(uiPath, "expected cpui ui executable")
	if err != nil {
		t.Fatal(err)
	}
	expectedBackend, err := canonicalRegularFile(backendPath, "expected cpui backend executable")
	if err != nil {
		t.Fatal(err)
	}
	if !strings.EqualFold(policy.DesktopPath, expectedUI) ||
		!strings.EqualFold(policy.ClientPath, expectedBackend) {
		t.Fatalf("unexpected CPUI policy paths: %#v", policy)
	}
	if err := fileintegrity.VerifySHA256(policy.DesktopPath, policy.DesktopSHA256); err != nil {
		t.Fatalf("CPUI UI pin: %v", err)
	}
	if err := fileintegrity.VerifySHA256(policy.ClientPath, policy.ClientSHA256); err != nil {
		t.Fatalf("CPUI backend pin: %v", err)
	}
	if strings.EqualFold(policy.DesktopSHA256, policy.ClientSHA256) {
		t.Fatal("CPUI UI and backend digests were unexpectedly identical")
	}
	if err := validateCoreServicePolicy(policy); err != nil {
		t.Fatalf("built CPUI policy rejected: %v", err)
	}
}

func TestBuildCoreServicePolicyRejectsMissingCPUIBackend(t *testing.T) {
	temporaryRoot := t.TempDir()
	installRoot := filepath.Join(temporaryRoot, "D-Apps", "LinkPilot")
	binDirectory := filepath.Join(temporaryRoot, "ProgramData", "LinkPilot", "Core", "bin")
	if err := os.MkdirAll(binDirectory, 0o700); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(installRoot, 0o700); err != nil {
		t.Fatal(err)
	}
	enginePath := filepath.Join(binDirectory, "linkpilot-engine.exe")
	uiPath := filepath.Join(installRoot, "linkpilot-ui.exe")
	tunPath := filepath.Join(binDirectory, "sing-box.exe")
	for path, contents := range map[string]string{
		enginePath: "engine",
		uiPath:     "cpui-ui",
		tunPath:    "sidecar",
	} {
		if err := os.WriteFile(path, []byte(contents), 0o600); err != nil {
			t.Fatal(err)
		}
	}
	if _, err := buildCoreServicePolicy(enginePath, uiPath); err == nil {
		t.Fatal("CPUI policy without linkpilot-backend.exe was accepted")
	}
}

func TestValidateCoreServicePolicyRejectsMismatchedCPUIClient(t *testing.T) {
	root := filepath.Join(t.TempDir(), "LinkPilot")
	other := filepath.Join(t.TempDir(), "Other")
	desktop := filepath.Join(root, "linkpilot-ui.exe")
	backend := filepath.Join(root, "linkpilot-backend.exe")
	tunExecutable := filepath.Join(t.TempDir(), "Core", "bin", "sing-box.exe")
	digest := strings.Repeat("a", 64)
	valid := coreServicePolicy{
		DesktopPath:         desktop,
		DesktopSHA256:       digest,
		ClientPath:          backend,
		ClientSHA256:        strings.Repeat("b", 64),
		TunExecutable:       tunExecutable,
		TunExecutableSHA256: digest,
	}
	if err := validateCoreServicePolicy(valid); err != nil {
		t.Fatalf("valid CPUI policy rejected: %v", err)
	}
	cases := map[string]coreServicePolicy{
		"backend in a different directory": func() coreServicePolicy {
			p := valid
			p.ClientPath = filepath.Join(other, "linkpilot-backend.exe")
			return p
		}(),
		"ui paired with linkpilot.exe client": func() coreServicePolicy {
			p := valid
			p.ClientPath = filepath.Join(root, "linkpilot.exe")
			return p
		}(),
		"wails desktop with backend client": func() coreServicePolicy {
			p := valid
			p.DesktopPath = filepath.Join(root, "linkpilot.exe")
			return p
		}(),
		"wails desktop with different client path": func() coreServicePolicy {
			p := valid
			p.DesktopPath = filepath.Join(root, "linkpilot.exe")
			p.ClientPath = filepath.Join(other, "linkpilot.exe")
			return p
		}(),
		"missing client digest": func() coreServicePolicy {
			p := valid
			p.ClientSHA256 = ""
			return p
		}(),
	}
	for name, policy := range cases {
		if err := validateCoreServicePolicy(policy); err == nil {
			t.Errorf("%s: mismatched policy was accepted", name)
		}
	}
}

func TestValidateServiceClientExecutableRequiresPathAndDigest(t *testing.T) {
	executable, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	executable, err = canonicalRegularFile(executable, "test executable")
	if err != nil {
		t.Fatal(err)
	}
	digest, err := fileintegrity.SHA256(executable)
	if err != nil {
		t.Fatal(err)
	}
	policy := coreServicePolicy{DesktopPath: executable, DesktopSHA256: digest}
	if err := validateServiceClientExecutable(uint32(os.Getpid()), policy); err != nil {
		t.Fatalf("current trusted process was rejected: %v", err)
	}
	policy.DesktopSHA256 = strings.Repeat("0", 64)
	if err := validateServiceClientExecutable(uint32(os.Getpid()), policy); err == nil {
		t.Fatal("client with a mismatched pinned digest was accepted")
	}
	policy.DesktopPath = filepath.Join(t.TempDir(), "different.exe")
	if err := os.WriteFile(policy.DesktopPath, []byte("different executable"), 0o600); err != nil {
		t.Fatal(err)
	}
	if err := validateServiceClientExecutable(uint32(os.Getpid()), policy); err == nil {
		t.Fatal("client at an untrusted path was accepted")
	}
}

func TestValidateServiceClientExecutableUsesExplicitClientPin(t *testing.T) {
	executable, err := os.Executable()
	if err != nil {
		t.Fatal(err)
	}
	executable, err = canonicalRegularFile(executable, "test executable")
	if err != nil {
		t.Fatal(err)
	}
	digest, err := fileintegrity.SHA256(executable)
	if err != nil {
		t.Fatal(err)
	}
	// The desktop image is a different path; only the client pin identifies
	// the running test process.
	policy := coreServicePolicy{
		DesktopPath:   filepath.Join(t.TempDir(), "linkpilot-ui.exe"),
		DesktopSHA256: strings.Repeat("0", 64),
		ClientPath:    executable,
		ClientSHA256:  digest,
	}
	if err := validateServiceClientExecutable(uint32(os.Getpid()), policy); err != nil {
		t.Fatalf("client pinned by ClientPath was rejected: %v", err)
	}
	policy.ClientSHA256 = strings.Repeat("f", 64)
	if err := validateServiceClientExecutable(uint32(os.Getpid()), policy); err == nil {
		t.Fatal("client with a mismatched explicit client digest was accepted")
	}
}

func TestPathWithinRejectsSiblingPrefix(t *testing.T) {
	root := filepath.Join(t.TempDir(), "LinkPilot")
	if !pathWithin(root, filepath.Join(root, "bin", "linkpilot-engine.exe")) {
		t.Fatal("installed child path was rejected")
	}
	if pathWithin(root, filepath.Join(filepath.Dir(root), "LinkPilot-Evil", "linkpilot-engine.exe")) {
		t.Fatal("sibling prefix escaped the install root")
	}
}

func TestFixedLocalVolumeRejectsUNCDesktopPath(t *testing.T) {
	if err := requireFixedLocalVolume(`\\server\share\LinkPilot\linkpilot.exe`, "desktop"); err == nil {
		t.Fatal("UNC desktop path was accepted for a machine Core policy")
	}
}

func TestCoreServiceLegacyCleanupTargetsAreCanonical(t *testing.T) {
	if coreServiceName != "LinkPilotCore" || legacyCoreServiceName != "HypoMuxCore" {
		t.Fatalf("unexpected service names: current=%q legacy=%q", coreServiceName, legacyCoreServiceName)
	}
	if coreServicePipeName != `\\.\pipe\LinkPilot-Core-Service` {
		t.Fatalf("unexpected Core pipe name: %q", coreServicePipeName)
	}
	if coreServicePolicyRegistryPath != `SOFTWARE\LinkPilot\CoreServicePolicy` ||
		legacyCoreServicePolicyRegistryPath != `SOFTWARE\HypoMux\CoreServicePolicy` {
		t.Fatalf("unexpected policy keys: current=%q legacy=%q", coreServicePolicyRegistryPath, legacyCoreServicePolicyRegistryPath)
	}
}

func TestLegacyNamesRejectedByCorePolicyValidation(t *testing.T) {
	root := filepath.Join(t.TempDir(), "LinkPilot")
	digest := strings.Repeat("a", 64)
	valid := coreServicePolicy{
		DesktopPath:         filepath.Join(root, "linkpilot-ui.exe"),
		DesktopSHA256:       digest,
		ClientPath:          filepath.Join(root, "linkpilot-backend.exe"),
		ClientSHA256:        digest,
		TunExecutable:       filepath.Join(t.TempDir(), "Core", "bin", "sing-box.exe"),
		TunExecutableSHA256: digest,
	}
	if err := validateCoreServicePolicy(valid); err != nil {
		t.Fatalf("valid LinkPilot policy rejected: %v", err)
	}
	legacy := map[string]coreServicePolicy{
		"legacy desktop and backend": func() coreServicePolicy {
			p := valid
			p.DesktopPath = filepath.Join(root, "hypomux-ui.exe")
			p.ClientPath = filepath.Join(root, "hypomux-backend.exe")
			return p
		}(),
		"legacy wails desktop": func() coreServicePolicy {
			p := valid
			p.DesktopPath = filepath.Join(root, "hypomux.exe")
			p.ClientPath = filepath.Join(root, "hypomux.exe")
			return p
		}(),
	}
	for name, policy := range legacy {
		if err := validateCoreServicePolicy(policy); err == nil {
			t.Errorf("%s: legacy policy was accepted", name)
		}
	}
}

func TestLegacyCleanupErrorClassification(t *testing.T) {
	if !isMissingOrDeletingServiceError(windows.ERROR_SERVICE_DOES_NOT_EXIST) ||
		!isMissingOrDeletingServiceError(windows.ERROR_SERVICE_MARKED_FOR_DELETE) {
		t.Fatal("missing/deleting service errors must be tolerated")
	}
	if isMissingOrDeletingServiceError(errors.New("access denied")) {
		t.Fatal("unrelated service error was tolerated")
	}
	if !isRegistryKeyMissing(registry.ErrNotExist) {
		t.Fatal("missing registry key error must be tolerated")
	}
	if isRegistryKeyMissing(errors.New("access denied")) {
		t.Fatal("unrelated registry error was tolerated")
	}
}
