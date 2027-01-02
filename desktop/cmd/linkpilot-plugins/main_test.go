package main

import (
	"bytes"
	"encoding/base64"
	"encoding/json"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
	"testing"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

const cliReferencePluginID = "linkpilot.docker-registry-rules"

func buildCLIReferencePlugin(t *testing.T) string {
	t.Helper()
	_, currentFile, _, ok := runtime.Caller(0)
	if !ok {
		t.Fatal("resolve test file path")
	}
	repoRoot := filepath.Clean(filepath.Join(filepath.Dir(currentFile), "..", "..", ".."))
	pluginSource := filepath.Join(repoRoot, "plugins", "docker-registry-rules")
	goBinary, err := exec.LookPath("go")
	if err != nil {
		goBinary = filepath.Join(runtime.GOROOT(), "bin", "go")
		if runtime.GOOS == "windows" {
			goBinary += ".exe"
		}
	}
	directory := filepath.Join(t.TempDir(), cliReferencePluginID)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		t.Fatalf("mkdir plugin package: %v", err)
	}
	commandName := "docker-registry-rules"
	if runtime.GOOS == "windows" {
		commandName += ".exe"
	}
	command := exec.Command(goBinary, "build", "-o", filepath.Join(directory, commandName), ".")
	command.Dir = pluginSource
	if combined, err := command.CombinedOutput(); err != nil {
		t.Fatalf("build reference plugin: %v\n%s", err, combined)
	}
	manifest, err := os.ReadFile(filepath.Join(pluginSource, "plugin.json"))
	if err != nil {
		t.Fatalf("read reference manifest: %v", err)
	}
	if err := os.WriteFile(filepath.Join(directory, "plugin.json"), manifest, 0o644); err != nil {
		t.Fatalf("write reference manifest: %v", err)
	}
	return directory
}

func buildCLIPluginPackage(t *testing.T, sourceName, commandName string) string {
	t.Helper()
	_, currentFile, _, ok := runtime.Caller(0)
	if !ok {
		t.Fatal("resolve test file path")
	}
	repoRoot := filepath.Clean(filepath.Join(filepath.Dir(currentFile), "..", "..", ".."))
	pluginSource := filepath.Join(repoRoot, "plugins", sourceName)
	goBinary, err := exec.LookPath("go")
	if err != nil {
		goBinary = filepath.Join(runtime.GOROOT(), "bin", "go")
		if runtime.GOOS == "windows" {
			goBinary += ".exe"
		}
	}
	directory := filepath.Join(t.TempDir(), sourceName)
	if err := os.MkdirAll(directory, 0o755); err != nil {
		t.Fatalf("mkdir plugin package: %v", err)
	}
	binaryName := commandName
	if runtime.GOOS == "windows" {
		binaryName += ".exe"
	}
	command := exec.Command(goBinary, "build", "-o", filepath.Join(directory, binaryName), ".")
	command.Dir = pluginSource
	if combined, err := command.CombinedOutput(); err != nil {
		t.Fatalf("build %s plugin: %v\n%s", sourceName, err, combined)
	}
	manifest, err := os.ReadFile(filepath.Join(pluginSource, "plugin.json"))
	if err != nil {
		t.Fatalf("read %s manifest: %v", sourceName, err)
	}
	if err := os.WriteFile(filepath.Join(directory, "plugin.json"), manifest, 0o644); err != nil {
		t.Fatalf("write %s manifest: %v", sourceName, err)
	}
	return directory
}

func TestCLIConfigCommands(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	dataDir := t.TempDir()
	configRoot := filepath.Join(t.TempDir(), "config-root")
	if err := os.MkdirAll(configRoot, 0o755); err != nil {
		t.Fatalf("mkdir config root: %v", err)
	}
	packageDir := buildCLIPluginPackage(t, "npm-registry", "npm-registry")
	const id = "linkpilot.npm-registry"
	invoke := func(args ...string) error {
		full := append([]string{"--data-dir", dataDir, "--config-root", configRoot}, args...)
		return run(full)
	}
	if err := invoke("install", packageDir); err != nil {
		t.Fatalf("install: %v", err)
	}
	if err := invoke("enable", id); err != nil {
		t.Fatalf("enable: %v", err)
	}
	npmrcPath := filepath.Join(configRoot, ".npmrc")
	original := "legacy-peer-deps=true\n"
	block := "# >>> LinkPilot managed block: linkpilot.npm-registry >>>\n" +
		"# Do not edit this block manually; LinkPilot may replace or remove it.\n" +
		"registry=https://registry.npmmirror.com/\n" +
		"# <<< LinkPilot managed block: linkpilot.npm-registry <<<\n"
	if err := os.WriteFile(npmrcPath, []byte(original), 0o600); err != nil {
		t.Fatalf("seed npmrc: %v", err)
	}
	if err := invoke("preview-config", id); err != nil {
		t.Fatalf("preview-config: %v", err)
	}
	if current, _ := os.ReadFile(npmrcPath); string(current) != original {
		t.Fatalf("preview-config mutated file: %q", current)
	}
	if err := invoke("apply-config", id); err != nil {
		t.Fatalf("apply-config: %v", err)
	}
	applied := original + block
	if current, _ := os.ReadFile(npmrcPath); string(current) != applied {
		t.Fatalf("apply-config wrote wrong content: %q", current)
	}
	backupPath := filepath.Join(dataDir, "plugins", "config", "backups", id, "npmrc.bak")
	if backup, err := os.ReadFile(backupPath); err != nil || string(backup) != original {
		t.Fatalf("backup missing or wrong: %q err=%v", backup, err)
	}
	if err := invoke("apply-config", id); err != nil {
		t.Fatalf("idempotent apply-config: %v", err)
	}
	if err := os.WriteFile(npmrcPath, []byte("drifted\n"), 0o600); err != nil {
		t.Fatalf("drift npmrc: %v", err)
	}
	if err := invoke("apply-config", id); err == nil {
		t.Fatal("expected apply-config conflict without --force")
	}
	if err := invoke("apply-config", id, "--force"); err != nil {
		t.Fatalf("forced apply-config: %v", err)
	}
	if current, _ := os.ReadFile(npmrcPath); string(current) != "drifted\n"+block {
		t.Fatalf("forced apply-config wrote wrong content: %q", current)
	}
	if err := os.WriteFile(npmrcPath, []byte("drifted again\n"), 0o600); err != nil {
		t.Fatalf("drift npmrc again: %v", err)
	}
	if err := invoke("restore-config", id, "--target", "npmrc"); err == nil {
		t.Fatal("expected restore-config conflict without --force")
	}
	if err := invoke("restore-config", id, "--target", "npmrc", "--force"); err != nil {
		t.Fatalf("restore-config: %v", err)
	}
	if current, _ := os.ReadFile(npmrcPath); string(current) != original {
		t.Fatalf("restore-config did not restore original: %q", current)
	}
	if _, err := os.Stat(backupPath); !os.IsNotExist(err) {
		t.Fatalf("backup should be removed after restore: %v", err)
	}
	if err := invoke("restore-config", id); err != nil {
		t.Fatalf("no-op restore-config: %v", err)
	}
	if err := invoke("restore-config", id, "--target", "../evil"); err == nil {
		t.Fatal("expected invalid restore target to fail")
	}
}

func runIsolatedGit(t *testing.T, gitBinary, dir string, env []string, args ...string) string {
	t.Helper()
	command := exec.Command(gitBinary, args...)
	command.Dir = dir
	command.Env = env
	var stdout, stderr bytes.Buffer
	command.Stdout = &stdout
	command.Stderr = &stderr
	if err := command.Run(); err != nil {
		t.Fatalf("git %s: %v\nstderr: %s", strings.Join(args, " "), err, stderr.String())
	}
	return strings.TrimSpace(stdout.String())
}

func isolatedGitEnv(t *testing.T, gitconfigPath string) []string {
	t.Helper()
	env := make([]string, 0, len(os.Environ())+8)
	for _, entry := range os.Environ() {
		name, _, _ := strings.Cut(entry, "=")
		upper := strings.ToUpper(name)
		switch {
		case strings.HasPrefix(upper, "GIT_CONFIG"),
			upper == "GIT_DIR",
			upper == "GIT_WORK_TREE",
			upper == "GIT_COMMON_DIR",
			upper == "GIT_INDEX_FILE",
			upper == "GIT_ALLOW_PROTOCOL":
			continue
		}
		env = append(env, entry)
	}
	env = append(env,
		"GIT_CONFIG_GLOBAL="+gitconfigPath,
		"GIT_CONFIG_NOSYSTEM=1",
		"GIT_ALLOW_PROTOCOL=file",
	)
	return env
}

func verifyGitCloneConfigSemantics(t *testing.T, gitconfigPath string) {
	t.Helper()
	gitBinary, err := exec.LookPath("git")
	if err != nil {
		t.Skip("git executable unavailable; skipping real Git config resolution check")
	}
	env := isolatedGitEnv(t, gitconfigPath)
	for _, check := range []struct {
		key  string
		want string
	}{
		{"url.https://proxy.example/.insteadOf", "https://codeberg.org/\nhttps://github.com/"},
		{"url.https://github.com/.pushInsteadOf", "https://github.com/"},
		{"url.https://codeberg.org/.pushInsteadOf", "https://codeberg.org/"},
		{"url.https://gitlab-proxy.example/.insteadOf", "https://gitlab.com/"},
		{"url.https://gitlab.com/.pushInsteadOf", "https://gitlab.com/"},
	} {
		got := runIsolatedGit(t, gitBinary, t.TempDir(), env, "config", "--file", gitconfigPath, "--get-all", check.key)
		got = strings.ReplaceAll(got, "\r\n", "\n")
		if got != check.want {
			t.Fatalf("git config %s mismatch:\nwant %q\ngot  %q", check.key, check.want, got)
		}
	}
	repoDir := t.TempDir()
	runIsolatedGit(t, gitBinary, repoDir, env, "init", "-q")
	runIsolatedGit(t, gitBinary, repoDir, env, "remote", "add", "github", "https://github.com/owner/repo.git")
	runIsolatedGit(t, gitBinary, repoDir, env, "remote", "add", "gitlab", "https://gitlab.com/owner/repo.git")
	runIsolatedGit(t, gitBinary, repoDir, env, "remote", "add", "codeberg", "https://codeberg.org/owner/repo.git")
	for _, check := range []struct {
		remote    string
		wantFetch string
		wantPush  string
	}{
		{"github", "https://proxy.example/owner/repo.git", "https://github.com/owner/repo.git"},
		{"gitlab", "https://gitlab-proxy.example/owner/repo.git", "https://gitlab.com/owner/repo.git"},
		{"codeberg", "https://proxy.example/owner/repo.git", "https://codeberg.org/owner/repo.git"},
	} {
		fetchURL := runIsolatedGit(t, gitBinary, repoDir, env, "remote", "get-url", check.remote)
		if fetchURL != check.wantFetch {
			t.Fatalf("git remote get-url %s mismatch: want %q got %q", check.remote, check.wantFetch, fetchURL)
		}
		pushURL := runIsolatedGit(t, gitBinary, repoDir, env, "remote", "get-url", "--push", check.remote)
		if pushURL != check.wantPush {
			t.Fatalf("git remote get-url --push %s mismatch: want %q got %q", check.remote, check.wantPush, pushURL)
		}
	}
}

func captureStdout(t *testing.T, fn func() error) (string, error) {
	t.Helper()
	reader, writer, err := os.Pipe()
	if err != nil {
		t.Fatalf("pipe: %v", err)
	}
	old := os.Stdout
	os.Stdout = writer
	runErr := fn()
	os.Stdout = old
	if err := writer.Close(); err != nil {
		t.Fatalf("close pipe writer: %v", err)
	}
	data, readErr := io.ReadAll(reader)
	reader.Close()
	if readErr != nil {
		t.Fatalf("read pipe: %v", readErr)
	}
	return string(data), runErr
}

func TestCLIRewriteURLAndGitConfig(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	dataDir := t.TempDir()
	configRoot := filepath.Join(t.TempDir(), "config-root")
	if err := os.MkdirAll(configRoot, 0o755); err != nil {
		t.Fatalf("mkdir config root: %v", err)
	}
	invoke := func(args ...string) error {
		full := append([]string{"--data-dir", dataDir, "--config-root", configRoot}, args...)
		return run(full)
	}
	invokeCapture := func(args ...string) (string, error) {
		return captureStdout(t, func() error { return invoke(args...) })
	}
	const githubID = "linkpilot.github-download"
	const gitID = "linkpilot.git-clone"
	githubPackage := buildCLIPluginPackage(t, "github-download", "github-download")
	gitPackage := buildCLIPluginPackage(t, "git-clone", "git-clone")
	for _, item := range []struct {
		dir string
		id  string
	}{
		{githubPackage, githubID},
		{gitPackage, gitID},
	} {
		if err := invoke("install", item.dir); err != nil {
			t.Fatalf("install %s: %v", item.id, err)
		}
		if err := invoke("enable", item.id); err != nil {
			t.Fatalf("enable %s: %v", item.id, err)
		}
	}

	const sourceURL = "https://github.com/owner/repo/archive/main.zip"
	// No prefix configured yet: empty but stable preview.
	emptyOutput, err := invokeCapture("rewrite-url", sourceURL, "--json")
	if err != nil {
		t.Fatalf("rewrite-url empty: %v", err)
	}
	var empty services.PluginURLRewritePreview
	if err := json.Unmarshal([]byte(emptyOutput), &empty); err != nil {
		t.Fatalf("decode rewrite-url empty output: %v\n%s", err, emptyOutput)
	}
	if empty.URL != sourceURL || empty.Rewrites == nil || len(empty.Rewrites) != 0 {
		t.Fatalf("unexpected empty rewrite preview: %+v", empty)
	}

	githubConfig := filepath.Join(t.TempDir(), "github.json")
	if err := os.WriteFile(githubConfig, []byte(`{"acceleration_prefix":"https://proxy.example"}`), 0o644); err != nil {
		t.Fatalf("write github config: %v", err)
	}
	if err := invoke("configure", githubID, githubConfig); err != nil {
		t.Fatalf("configure github-download: %v", err)
	}
	wantAccelerated := "https://proxy.example/" + sourceURL
	jsonOutput, err := invokeCapture("rewrite-url", sourceURL, "--json")
	if err != nil {
		t.Fatalf("rewrite-url --json: %v", err)
	}
	var preview services.PluginURLRewritePreview
	if err := json.Unmarshal([]byte(jsonOutput), &preview); err != nil {
		t.Fatalf("decode rewrite-url output: %v\n%s", err, jsonOutput)
	}
	if len(preview.Rewrites) != 1 || preview.Rewrites[0].PluginID != githubID ||
		preview.Rewrites[0].AcceleratedURL != wantAccelerated {
		t.Fatalf("unexpected rewrite preview: %+v", preview)
	}
	textOutput, err := invokeCapture("rewrite-url", sourceURL)
	if err != nil {
		t.Fatalf("rewrite-url text: %v", err)
	}
	if !strings.Contains(textOutput, wantAccelerated) {
		t.Fatalf("rewrite-url text missing accelerated url: %q", textOutput)
	}
	if err := invoke("rewrite-url", "not-a-url"); err == nil {
		t.Fatal("expected invalid rewrite-url to fail")
	}

	gitconfigPath := filepath.Join(configRoot, ".gitconfig")
	original := "[user]\n\tname = Test User\n\temail = test@example.com"
	if err := os.WriteFile(gitconfigPath, []byte(original), 0o600); err != nil {
		t.Fatalf("seed gitconfig: %v", err)
	}
	// Empty prefix and default-off routing produce no config proposal.
	if err := invoke("preview-config", gitID); err != nil {
		t.Fatalf("preview-config git-clone defaults: %v", err)
	}
	if current, _ := os.ReadFile(gitconfigPath); string(current) != original {
		t.Fatalf("preview-config mutated gitconfig: %q", current)
	}
	if err := invoke("apply-config", gitID); err != nil {
		t.Fatalf("apply-config git-clone defaults: %v", err)
	}
	if current, _ := os.ReadFile(gitconfigPath); string(current) != original {
		t.Fatalf("default git-clone apply mutated gitconfig: %q", current)
	}

	gitConfig := filepath.Join(t.TempDir(), "git.json")
	if err := os.WriteFile(gitConfig, []byte(`{
		"acceleration_prefix": "https://proxy.example",
		"host_prefixes": ["gitlab.com=https://gitlab-proxy.example/"],
		"accelerate_gitlab": true,
		"custom_hosts": ["codeberg.org"]
	}`), 0o644); err != nil {
		t.Fatalf("write git config: %v", err)
	}
	if err := invoke("configure", gitID, gitConfig); err != nil {
		t.Fatalf("configure git-clone: %v", err)
	}
	if err := invoke("preview-config", gitID); err != nil {
		t.Fatalf("preview-config git-clone: %v", err)
	}
	if current, _ := os.ReadFile(gitconfigPath); string(current) != original {
		t.Fatalf("preview-config mutated gitconfig: %q", current)
	}
	if err := invoke("apply-config", gitID); err != nil {
		t.Fatalf("apply-config git-clone: %v", err)
	}
	appliedRaw, err := os.ReadFile(gitconfigPath)
	if err != nil {
		t.Fatalf("read applied gitconfig: %v", err)
	}
	applied := string(appliedRaw)
	for _, expected := range []string{
		original,
		"# >>> LinkPilot managed block: " + gitID + " >>>",
		"# <<< LinkPilot managed block: " + gitID + " <<<",
		`[url "https://proxy.example/"]`,
		"\tinsteadOf = https://github.com/",
		"\tinsteadOf = https://codeberg.org/",
		`[url "https://gitlab-proxy.example/"]`,
		"\tinsteadOf = https://gitlab.com/",
		`[url "https://github.com/"]`,
		"\tpushInsteadOf = https://github.com/",
		`[url "https://codeberg.org/"]`,
		"\tpushInsteadOf = https://codeberg.org/",
		`[url "https://gitlab.com/"]`,
		"\tpushInsteadOf = https://gitlab.com/",
	} {
		if !strings.Contains(applied, expected) {
			t.Fatalf("applied gitconfig missing %q:\n%s", expected, applied)
		}
	}
	// Verify real Git resolution against the isolated config root only:
	// fetch/clone URLs go through the prefix, push URLs stay direct.
	verifyGitCloneConfigSemantics(t, gitconfigPath)
	// Apply is idempotent and does not duplicate blocks.
	if err := invoke("apply-config", gitID); err != nil {
		t.Fatalf("idempotent apply-config git-clone: %v", err)
	}
	reapplied, _ := os.ReadFile(gitconfigPath)
	if string(reapplied) != applied {
		t.Fatalf("idempotent apply changed gitconfig:\n%s", reapplied)
	}
	if err := invoke("restore-config", gitID, "--target", "git_config"); err != nil {
		t.Fatalf("restore-config git-clone: %v", err)
	}
	if restored, _ := os.ReadFile(gitconfigPath); string(restored) != original {
		t.Fatalf("restore-config did not restore exact original bytes: %q", restored)
	}
}

func TestCLIEndToEndWithReferencePlugin(t *testing.T) {
	t.Setenv("LINKPILOT_DATA_DIR", t.TempDir())
	dataDir := t.TempDir()
	packageDir := buildCLIReferencePlugin(t)

	invoke := func(args ...string) error {
		full := append([]string{"--data-dir", dataDir}, args...)
		return run(full)
	}
	if err := invoke("list"); err != nil {
		t.Fatalf("list empty: %v", err)
	}
	if err := invoke("install", packageDir); err != nil {
		t.Fatalf("install: %v", err)
	}
	if err := invoke("inspect", cliReferencePluginID); err != nil {
		t.Fatalf("inspect: %v", err)
	}
	if err := invoke("enable", cliReferencePluginID); err != nil {
		t.Fatalf("enable: %v", err)
	}
	if err := invoke("preview-rules", cliReferencePluginID, "--outbound", "direct"); err != nil {
		t.Fatalf("preview-rules: %v", err)
	}
	if err := invoke("preview-rules", cliReferencePluginID); err == nil {
		t.Fatal("expected preview-rules without --outbound to fail")
	}
	if err := invoke("apply-rules", cliReferencePluginID, "--outbound=aggregation"); err != nil {
		t.Fatalf("apply-rules: %v", err)
	}
	settings := services.NewSettingsService()
	if rules := settings.Get().RoutingRules; len(rules) != 14 {
		t.Fatalf("apply-rules did not persist 14 rules: %d", len(rules))
	}
	for _, rule := range settings.Get().RoutingRules {
		if rule.Outbound != "aggregation" {
			t.Fatalf("unexpected saved rule: %+v", rule)
		}
	}

	configFile := filepath.Join(t.TempDir(), "config.json")
	if err := os.WriteFile(configFile, []byte(`{"include_ghcr":false}`), 0o644); err != nil {
		t.Fatalf("write config: %v", err)
	}
	if err := invoke("disable", cliReferencePluginID); err != nil {
		t.Fatalf("disable: %v", err)
	}
	if err := invoke("configure", cliReferencePluginID, configFile); err != nil {
		t.Fatalf("configure: %v", err)
	}
	if err := invoke("enable", cliReferencePluginID); err != nil {
		t.Fatalf("re-enable: %v", err)
	}
	if err := invoke("logs", cliReferencePluginID, "--tail=4096"); err != nil {
		t.Fatalf("logs: %v", err)
	}
	if err := invoke("logs", cliReferencePluginID, "--tail", "0"); err == nil {
		t.Fatal("expected invalid --tail to fail")
	}

	// Invalid configure inputs must be rejected before reaching the service.
	badConfigs := map[string]string{
		"null":   `null`,
		"array":  `[]`,
		"double": `{} {}`,
	}
	for name, content := range badConfigs {
		path := filepath.Join(t.TempDir(), name+".json")
		if err := os.WriteFile(path, []byte(content), 0o644); err != nil {
			t.Fatalf("write %s config: %v", name, err)
		}
		if err := invoke("configure", cliReferencePluginID, path); err == nil {
			t.Fatalf("expected invalid config %s to fail", name)
		}
	}

	publicKey := base64.StdEncoding.EncodeToString(make([]byte, 32))
	if err := invoke("trust-key", "cli-test-key", "--public-key", publicKey, "--comment", "cli test"); err != nil {
		t.Fatalf("trust-key: %v", err)
	}
	if err := invoke("trust-list"); err != nil {
		t.Fatalf("trust-list: %v", err)
	}
	if err := invoke("untrust-key", "cli-test-key"); err != nil {
		t.Fatalf("untrust-key: %v", err)
	}
	if err := invoke("uninstall", cliReferencePluginID); err != nil {
		t.Fatalf("uninstall: %v", err)
	}
	if _, err := os.Stat(filepath.Join(dataDir, "plugins", "state.json")); err != nil {
		t.Fatalf("plugin state missing: %v", err)
	}
	if err := invoke("enable", cliReferencePluginID); err == nil || !strings.Contains(err.Error(), "未安装") {
		t.Fatalf("expected uninstalled error, got %v", err)
	}
	if err := invoke("unknown-command"); err == nil {
		t.Fatal("expected unknown command to fail")
	}
}
