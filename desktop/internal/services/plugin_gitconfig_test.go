package services

import (
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestGitConfigManagedBlockHelpers(t *testing.T) {
	const id = "linkpilot.git-clone"
	const otherID = "linkpilot.other-plugin"
	body := "[url \"https://proxy.example/\"]\n\tinsteadOf = https://github.com/\n"
	wrapped := wrapGitConfigManagedBlock(id, body)
	if !strings.HasPrefix(wrapped, "# >>> LinkPilot managed block: linkpilot.git-clone >>>\n") {
		t.Fatalf("unexpected begin marker: %q", wrapped)
	}
	if !strings.HasSuffix(wrapped, "# <<< LinkPilot managed block: linkpilot.git-clone <<<\n") {
		t.Fatalf("unexpected end marker: %q", wrapped)
	}
	if !strings.Contains(wrapped, gitConfigBlockWarning+"\n") {
		t.Fatalf("missing warning line: %q", wrapped)
	}
	// Missing trailing newline in the plugin body is normalized.
	if got := wrapGitConfigManagedBlock(id, "x"); got != wrapGitConfigManagedBlock(id, "x\n") {
		t.Fatalf("body newline normalization mismatch")
	}
	// CRLF is normalized inside the managed block.
	if got := wrapGitConfigManagedBlock(id, "a\r\nb\r\n"); strings.Contains(got, "\r") {
		t.Fatalf("expected normalized LF, got %q", got)
	}
	if err := validateGitConfigManagedBody(body); err != nil {
		t.Fatalf("plain body rejected: %v", err)
	}
	for _, bad := range []string{
		"# >>> LinkPilot managed block: linkpilot.evil >>>\n",
		"  # <<< LinkPilot managed block: linkpilot.evil <<<\n",
		"a\r\n# >>> LinkPilot managed block: linkpilot.evil >>>\r\n",
	} {
		if err := validateGitConfigManagedBody(bad); err == nil {
			t.Fatalf("marker injection not rejected: %q", bad)
		}
	}

	user := []byte("[user]\n\tname = Test User")
	merged, found, separator, err := mergeGitConfigManagedBlock(user, true, id, body)
	if err != nil {
		t.Fatalf("merge new block: %v", err)
	}
	if found || !separator {
		t.Fatalf("expected new block with separator, found=%v separator=%v", found, separator)
	}
	want := string(user) + "\n" + wrapped
	if string(merged) != want {
		t.Fatalf("unexpected merged content:\nwant %q\ngot  %q", want, merged)
	}

	// Preview/merge must not mutate original bytes.
	if string(user) != "[user]\n\tname = Test User" {
		t.Fatalf("merge mutated input: %q", user)
	}

	// Replacing an existing block preserves surrounding content.
	bodyUpdated := "[url \"https://new.example/\"]\n\tinsteadOf = https://github.com/\n"
	replaced, found, separator, err := mergeGitConfigManagedBlock(merged, true, id, bodyUpdated)
	if err != nil {
		t.Fatalf("replace block: %v", err)
	}
	if !found || separator {
		t.Fatalf("expected replacement without new separator, found=%v separator=%v", found, separator)
	}
	wantReplaced := string(user) + "\n" + wrapGitConfigManagedBlock(id, bodyUpdated)
	if string(replaced) != wantReplaced {
		t.Fatalf("unexpected replaced content:\nwant %q\ngot  %q", wantReplaced, replaced)
	}

	// A block appended to non-empty file with existing trailing newline does not
	// add a separator.
	withNewline := []byte("[user]\n\tname = Test User\n")
	mergedNL, _, separator, err := mergeGitConfigManagedBlock(withNewline, true, id, body)
	if err != nil || separator {
		t.Fatalf("merge trailing newline: separator=%v err=%v", separator, err)
	}
	if string(mergedNL) != string(withNewline)+wrapped {
		t.Fatalf("unexpected merge result with trailing newline: %q", mergedNL)
	}

	// Empty or absent file starts with the block and no separator.
	for _, tc := range []struct {
		name   string
		data   []byte
		exists bool
	}{
		{"absent", nil, false},
		{"empty existing", []byte{}, true},
	} {
		if got, _, sep, err := mergeGitConfigManagedBlock(tc.data, tc.exists, id, body); err != nil || string(got) != wrapped || sep {
			t.Fatalf("%s: got=%q sep=%v err=%v", tc.name, got, sep, err)
		}
	}

	// A second managed block for another plugin is preserved when inserting,
	// replacing and removing.
	otherBody := "[url \"https://other.example/\"]\n\tinsteadOf = https://gitlab.com/\n"
	otherWrapped := wrapGitConfigManagedBlock(otherID, otherBody)
	multi := []byte("prefix\n" + otherWrapped + "suffix\n")
	mergedMulti, found, separator, err := mergeGitConfigManagedBlock(multi, true, id, body)
	if err != nil || found || separator {
		t.Fatalf("merge alongside other block: found=%v sep=%v err=%v", found, separator, err)
	}
	if !strings.Contains(string(mergedMulti), otherWrapped) || !strings.HasPrefix(string(mergedMulti), "prefix\n"+otherWrapped) || !strings.HasSuffix(string(mergedMulti), "suffix\n"+wrapped) {
		t.Fatalf("unexpected multi-block merge: %q", mergedMulti)
	}
	removed, found, err := removeGitConfigManagedBlock(mergedMulti, id, separator)
	if err != nil || !found {
		t.Fatalf("remove our block: found=%v err=%v", found, err)
	}
	if string(removed) != string(multi) {
		t.Fatalf("removing our block damaged other content: want %q got %q", multi, removed)
	}

	// Removing a block that was appended with a separator removes the separator.
	restored, found, err := removeGitConfigManagedBlock(merged, id, true)
	if err != nil || !found {
		t.Fatalf("remove appended block: found=%v err=%v", found, err)
	}
	if string(restored) != string(user) {
		t.Fatalf("restore did not recover original bytes: want %q got %q", user, restored)
	}
	// Without the separator flag (e.g. block replaced in place), only the block
	// line range is removed.
	restoredNoSep, found, err := removeGitConfigManagedBlock(merged, id, false)
	if err != nil || !found {
		t.Fatalf("remove without separator: found=%v err=%v", found, err)
	}
	if string(restoredNoSep) != string(user)+"\n" {
		t.Fatalf("unexpected removal without separator flag: %q", restoredNoSep)
	}
	// Removing a missing block is a no-op.
	same, found, err := removeGitConfigManagedBlock(user, id, false)
	if err != nil || found || string(same) != string(user) {
		t.Fatalf("missing block removal: found=%v err=%v data=%q", found, err, same)
	}
}

func TestParseGitConfigManagedBlocksRejectsMalformedMarkers(t *testing.T) {
	const id = "linkpilot.git-clone"
	body := "[url \"https://proxy.example/\"]\n\tinsteadOf = https://github.com/\n"
	wrapped := wrapGitConfigManagedBlock(id, body)
	other := wrapGitConfigManagedBlock("linkpilot.other-plugin", "[user]\n\tname = x\n")
	cases := map[string]string{
		"begin only":            "# >>> LinkPilot managed block: " + id + " >>>\n",
		"end only":              "# <<< LinkPilot managed block: " + id + " <<<\n",
		"mismatched markers":    strings.Replace(wrapped, id+" <<<", "linkpilot.other-plugin <<<", 1),
		"invalid begin marker":  strings.Replace(wrapped, id+" >>>", id+" >>> extra", 1),
		"invalid end marker":    strings.Replace(wrapped, id+" <<<", id+" <<< extra", 1),
		"invalid id":            "# >>> LinkPilot managed block: Bad ID >>>\n# <<< LinkPilot managed block: Bad ID <<<\n",
		"nested blocks":         "# >>> LinkPilot managed block: " + id + " >>>\n" + wrapped,
		"duplicate plugin":      wrapped + wrapped,
		"duplicate other order": other + wrapped + other,
	}
	for name, data := range cases {
		t.Run(name, func(t *testing.T) {
			if _, err := parseGitConfigManagedBlocks([]byte(data)); err == nil {
				t.Fatalf("expected malformed managed blocks to be rejected: %q", data)
			}
		})
	}
	if _, err := parseGitConfigManagedBlocks([]byte("user = value\n" + wrapped + "tail\n" + other)); err != nil {
		t.Fatalf("well-formed multiple blocks rejected: %v", err)
	}
}

func TestValidatePluginConfigFilesOutputRejectsGitConfigMarkerInjection(t *testing.T) {
	makeRaw := func(content string) json.RawMessage {
		encoded, err := json.Marshal(map[string]any{
			"files": []map[string]any{{"target": "git_config", "content": content}},
		})
		if err != nil {
			t.Fatalf("marshal: %v", err)
		}
		return encoded
	}
	valid := makeRaw("[url \"https://proxy.example/\"]\n\tinsteadOf = https://github.com/\n")
	files, err := ValidatePluginConfigFilesOutput(valid)
	if err != nil || len(files) != 1 || files[0].Target != "git_config" {
		t.Fatalf("valid git_config output rejected: files=%+v err=%v", files, err)
	}
	for _, content := range []string{
		"# >>> LinkPilot managed block: linkpilot.evil >>>\n",
		"x\n# <<< LinkPilot managed block: linkpilot.evil <<<\n",
		"x\r\n  # >>> LinkPilot managed block: linkpilot.evil >>>\r\n",
	} {
		if _, err := ValidatePluginConfigFilesOutput(makeRaw(content)); err == nil {
			t.Fatalf("expected marker injection rejection for %q", content)
		}
	}
	// Managed block markers are reserved for the host in every config.files
	// target, not only git_config.
	for _, target := range []string{"npmrc", "pip_conf", "uv_toml", "cargo_config"} {
		other, err := json.Marshal(map[string]any{
			"files": []map[string]any{{"target": target, "content": "# >>> LinkPilot managed block: linkpilot.evil >>>\n"}},
		})
		if err != nil {
			t.Fatalf("marshal %s target: %v", target, err)
		}
		if _, err := ValidatePluginConfigFilesOutput(other); err == nil {
			t.Fatalf("%s marker injection should be rejected", target)
		}
	}
}

func TestPluginConfigGitCloneManagedBlockLifecycle(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "git-clone", "git-clone")
	const id = "linkpilot.git-clone"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	// Default config has no acceleration prefix and routing stays off.
	previewEmpty, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig with defaults: %v", err)
	}
	if len(previewEmpty.Files) != 0 {
		t.Fatalf("expected no proposed files without prefix, got %+v", previewEmpty.Files)
	}
	rules, err := service.PreviewRoutingRules(context.Background(), id, "direct")
	if err != nil {
		t.Fatalf("PreviewRoutingRules: %v", err)
	}
	if len(rules.Rules) != 0 {
		t.Fatalf("expected routing disabled by default, got %+v", rules.Rules)
	}

	gitconfigPath := filepath.Join(configRoot, ".gitconfig")
	original := []byte("[user]\n\tname = Secret User\n\temail = secret@example.com\n[core]\n\teditor = vim\n")
	if err := os.WriteFile(gitconfigPath, original, 0o600); err != nil {
		t.Fatalf("seed gitconfig: %v", err)
	}
	// Give the file no trailing newline to verify separator handling.
	if err := os.WriteFile(gitconfigPath, []byte("[user]\n\tname = Secret User"), 0o600); err != nil {
		t.Fatalf("seed gitconfig without newline: %v", err)
	}
	original = []byte("[user]\n\tname = Secret User")
	if _, err := service.Configure(id, map[string]any{
		"acceleration_prefix": "https://proxy.example/mirror",
	}); err != nil {
		t.Fatalf("Configure: %v", err)
	}
	preview, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig: %v", err)
	}
	if len(preview.Files) != 1 {
		t.Fatalf("expected 1 preview file, got %+v", preview.Files)
	}
	file := preview.Files[0]
	if file.Target != "git_config" || file.DisplayPath != "~/.gitconfig" || file.Status != "pending" || !file.Exists || !file.DiffersFromCurrent || file.Applied || file.BackupAvailable {
		t.Fatalf("unexpected preview file: %+v", file)
	}
	wantBlock := wrapGitConfigManagedBlock(id, "[url \"https://proxy.example/mirror/\"]\n\tinsteadOf = https://github.com/\n\n[url \"https://github.com/\"]\n\tpushInsteadOf = https://github.com/\n")
	if file.Content != wantBlock {
		t.Fatalf("preview content must be only the managed block:\nwant %q\ngot  %q", wantBlock, file.Content)
	}
	if strings.Contains(file.Content, "Secret User") || strings.Contains(file.Content, "editor") {
		t.Fatalf("preview leaked unrelated user config: %q", file.Content)
	}
	if current, _ := os.ReadFile(gitconfigPath); string(current) != string(original) {
		t.Fatalf("preview changed gitconfig: %q", current)
	}

	applied, err := service.ApplyConfig(context.Background(), id, false)
	if err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	if len(applied.Files) != 1 || !applied.Files[0].Changed || !applied.Files[0].BackupCreated {
		t.Fatalf("unexpected apply result: %+v", applied)
	}
	merged, err := os.ReadFile(gitconfigPath)
	if err != nil {
		t.Fatalf("read applied gitconfig: %v", err)
	}
	if string(merged) != string(original)+"\n"+wantBlock {
		t.Fatalf("unexpected applied gitconfig:\nwant %q\ngot  %q", string(original)+"\n"+wantBlock, merged)
	}
	backup, err := os.ReadFile(service.configBackupPath(id, "git_config"))
	if err != nil || string(backup) != string(original) {
		t.Fatalf("backup mismatch: %q err=%v", backup, err)
	}
	if strings.Contains(string(backup), "insteadOf") {
		t.Fatalf("backup contains plugin content: %q", backup)
	}
	previewApplied, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig after apply: %v", err)
	}
	if previewApplied.Files[0].Status != "applied" || previewApplied.Files[0].DiffersFromCurrent || !previewApplied.Files[0].Applied || !previewApplied.Files[0].BackupAvailable {
		t.Fatalf("unexpected preview after apply: %+v", previewApplied.Files[0])
	}

	// Idempotent second apply keeps the same file and original backup.
	again, err := service.ApplyConfig(context.Background(), id, false)
	if err != nil || again.Files[0].Changed || again.Files[0].BackupCreated {
		t.Fatalf("expected idempotent apply: result=%+v err=%v", again, err)
	}
	if current, _ := os.ReadFile(gitconfigPath); string(current) != string(merged) {
		t.Fatalf("idempotent apply changed gitconfig: %q", current)
	}

	// Updating the prefix replaces only the managed block.
	if _, err := service.Configure(id, map[string]any{
		"acceleration_prefix": "https://new-proxy.example/",
		"accelerate_gitlab":   true,
	}); err != nil {
		t.Fatalf("Configure updated: %v", err)
	}
	previewUpdated, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig updated: %v", err)
	}
	if !previewUpdated.Files[0].DiffersFromCurrent {
		t.Fatalf("expected updated block to differ")
	}
	updated, err := service.ApplyConfig(context.Background(), id, false)
	if err != nil || !updated.Files[0].Changed || updated.Files[0].BackupCreated {
		t.Fatalf("updated ApplyConfig: result=%+v err=%v", updated, err)
	}
	wantUpdatedBlock := wrapGitConfigManagedBlock(id, strings.Join([]string{
		`[url "https://new-proxy.example/"]`,
		"\tinsteadOf = https://github.com/",
		"\tinsteadOf = https://gitlab.com/",
		``,
		`[url "https://github.com/"]`,
		"\tpushInsteadOf = https://github.com/",
		``,
		`[url "https://gitlab.com/"]`,
		"\tpushInsteadOf = https://gitlab.com/",
		"",
	}, "\n"))
	current, _ := os.ReadFile(gitconfigPath)
	if string(current) != string(original)+"\n"+wantUpdatedBlock {
		t.Fatalf("unexpected updated gitconfig:\nwant %q\ngot  %q", string(original)+"\n"+wantUpdatedBlock, current)
	}
	if backup, _ := os.ReadFile(service.configBackupPath(id, "git_config")); string(backup) != string(original) {
		t.Fatalf("backup changed on update: %q", backup)
	}

	// Restore returns the exact original bytes and removes backup/state.
	restored, err := service.RestoreConfig(context.Background(), id, "git_config", false)
	if err != nil {
		t.Fatalf("RestoreConfig: %v", err)
	}
	if len(restored.Files) != 1 || !restored.Files[0].Restored || !restored.Files[0].RestoredOriginal || restored.Files[0].RemovedFile {
		t.Fatalf("unexpected restore result: %+v", restored)
	}
	if data, _ := os.ReadFile(gitconfigPath); string(data) != string(original) {
		t.Fatalf("restore did not recover original bytes: want %q got %q", original, data)
	}
	if _, err := os.Stat(service.configBackupPath(id, "git_config")); !os.IsNotExist(err) {
		t.Fatalf("backup should be removed after restore: %v", err)
	}
}

func TestPluginConfigGitCloneProtectPushDisabledWarnsAndMatchesLegacyBlock(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "git-clone", "git-clone")
	const id = "linkpilot.git-clone"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	if _, err := service.Configure(id, map[string]any{
		"acceleration_prefix": "https://proxy.example/",
		"protect_push":        false,
	}); err != nil {
		t.Fatalf("Configure: %v", err)
	}
	preview, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig: %v", err)
	}
	if len(preview.Files) != 1 {
		t.Fatalf("expected 1 preview file, got %+v", preview.Files)
	}
	wantBody := "# Warning: protect_push is disabled; pushes and HTTPS auth traffic also go through the acceleration prefix.\n\n[url \"https://proxy.example/\"]\n\tinsteadOf = https://github.com/\n"
	wantBlock := wrapGitConfigManagedBlock(id, wantBody)
	if preview.Files[0].Content != wantBlock {
		t.Fatalf("unexpected protect_push=false preview block:\nwant %q\ngot  %q", wantBlock, preview.Files[0].Content)
	}
	if strings.Contains(preview.Files[0].Content, "pushInsteadOf") {
		t.Fatalf("protect_push=false must not emit pushInsteadOf: %q", preview.Files[0].Content)
	}
	if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	gitconfigPath := filepath.Join(configRoot, ".gitconfig")
	applied, err := os.ReadFile(gitconfigPath)
	if err != nil {
		t.Fatalf("read applied gitconfig: %v", err)
	}
	if string(applied) != wantBlock {
		t.Fatalf("unexpected applied protect_push=false gitconfig:\nwant %q\ngot  %q", wantBlock, applied)
	}
	restored, err := service.RestoreConfig(context.Background(), id, "", false)
	if err != nil {
		t.Fatalf("RestoreConfig: %v", err)
	}
	if len(restored.Files) != 1 || !restored.Files[0].Restored || !restored.Files[0].RemovedFile {
		t.Fatalf("unexpected restore result: %+v", restored)
	}
	if _, err := os.Stat(gitconfigPath); !os.IsNotExist(err) {
		t.Fatalf("expected created gitconfig to be removed: %v", err)
	}
}

func TestPluginConfigGitCloneRemovesCreatedFileAndPreservesUserEdits(t *testing.T) {
	t.Run("created file removed on restore", func(t *testing.T) {
		service, configRoot := newPluginConfigTestService(t)
		packageDir := buildPluginPackage(t, "git-clone", "git-clone")
		const id = "linkpilot.git-clone"
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		if _, err := service.Configure(id, map[string]any{"acceleration_prefix": "https://proxy.example/"}); err != nil {
			t.Fatalf("Configure: %v", err)
		}
		gitconfigPath := filepath.Join(configRoot, ".gitconfig")
		applied, err := service.ApplyConfig(context.Background(), id, false)
		if err != nil || !applied.Files[0].Changed || applied.Files[0].BackupCreated {
			t.Fatalf("apply on absent file: result=%+v err=%v", applied, err)
		}
		if _, err := os.Stat(gitconfigPath); err != nil {
			t.Fatalf("expected created gitconfig: %v", err)
		}
		restored, err := service.RestoreConfig(context.Background(), id, "", false)
		if err != nil {
			t.Fatalf("RestoreConfig: %v", err)
		}
		if len(restored.Files) != 1 || !restored.Files[0].Restored || restored.Files[0].RestoredOriginal || !restored.Files[0].RemovedFile {
			t.Fatalf("unexpected restore result: %+v", restored)
		}
		if _, err := os.Stat(gitconfigPath); !os.IsNotExist(err) {
			t.Fatalf("expected created gitconfig to be removed: %v", err)
		}
	})

	t.Run("drift refusal then forced restore preserves user edits", func(t *testing.T) {
		service, configRoot := newPluginConfigTestService(t)
		packageDir := buildPluginPackage(t, "git-clone", "git-clone")
		const id = "linkpilot.git-clone"
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		if _, err := service.Configure(id, map[string]any{"acceleration_prefix": "https://proxy.example/"}); err != nil {
			t.Fatalf("Configure: %v", err)
		}
		gitconfigPath := filepath.Join(configRoot, ".gitconfig")
		original := []byte("[user]\n\tname = Keep Me\n")
		if err := os.WriteFile(gitconfigPath, original, 0o600); err != nil {
			t.Fatalf("seed gitconfig: %v", err)
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
			t.Fatalf("ApplyConfig: %v", err)
		}
		// User appends unrelated content after the managed block.
		appliedData, _ := os.ReadFile(gitconfigPath)
		edited := append(append([]byte(nil), appliedData...), []byte("[alias]\n\tco = checkout\n")...)
		if err := os.WriteFile(gitconfigPath, edited, 0o600); err != nil {
			t.Fatalf("edit gitconfig: %v", err)
		}
		preview, err := service.PreviewConfig(context.Background(), id)
		if err != nil {
			t.Fatalf("PreviewConfig drifted: %v", err)
		}
		if preview.Files[0].Status != "drifted" || preview.Files[0].DiffersFromCurrent {
			t.Fatalf("expected drifted preview with unchanged block, got %+v", preview.Files[0])
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err == nil || !strings.Contains(err.Error(), "强制") {
			t.Fatalf("expected apply conflict, got %v", err)
		}
		if _, err := service.RestoreConfig(context.Background(), id, "git_config", false); err == nil || !strings.Contains(err.Error(), "强制") {
			t.Fatalf("expected restore conflict, got %v", err)
		}
		if current, _ := os.ReadFile(gitconfigPath); string(current) != string(edited) {
			t.Fatalf("conflict handling changed gitconfig: %q", current)
		}
		// Forced restore removes only the managed block and keeps the user edit.
		restored, err := service.RestoreConfig(context.Background(), id, "git_config", true)
		if err != nil {
			t.Fatalf("forced RestoreConfig: %v", err)
		}
		if len(restored.Files) != 1 || !restored.Files[0].Restored || restored.Files[0].RemovedFile {
			t.Fatalf("unexpected forced restore result: %+v", restored)
		}
		want := string(original) + "[alias]\n\tco = checkout\n"
		if current, _ := os.ReadFile(gitconfigPath); string(current) != want {
			t.Fatalf("forced restore did not preserve user edits:\nwant %q\ngot  %q", want, current)
		}
	})

	t.Run("malformed markers prevent preview and apply", func(t *testing.T) {
		service, configRoot := newPluginConfigTestService(t)
		packageDir := buildPluginPackage(t, "git-clone", "git-clone")
		const id = "linkpilot.git-clone"
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		if _, err := service.Configure(id, map[string]any{"acceleration_prefix": "https://proxy.example/"}); err != nil {
			t.Fatalf("Configure: %v", err)
		}
		gitconfigPath := filepath.Join(configRoot, ".gitconfig")
		malformed := []byte("[user]\n\tname = Keep\n# >>> LinkPilot managed block: linkpilot.git-clone >>>\n[url \"https://x/\"]\n")
		if err := os.WriteFile(gitconfigPath, malformed, 0o600); err != nil {
			t.Fatalf("seed malformed gitconfig: %v", err)
		}
		if _, err := service.PreviewConfig(context.Background(), id); err == nil || !strings.Contains(err.Error(), "托管块") {
			t.Fatalf("expected malformed marker preview error, got %v", err)
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err == nil || !strings.Contains(err.Error(), "托管块") {
			t.Fatalf("expected malformed marker apply error, got %v", err)
		}
		if current, _ := os.ReadFile(gitconfigPath); string(current) != string(malformed) {
			t.Fatalf("malformed gitconfig was modified: %q", current)
		}
	})

	t.Run("uninstall keeps restore possible", func(t *testing.T) {
		service, configRoot := newPluginConfigTestService(t)
		packageDir := buildPluginPackage(t, "git-clone", "git-clone")
		const id = "linkpilot.git-clone"
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		if _, err := service.Configure(id, map[string]any{"acceleration_prefix": "https://proxy.example/"}); err != nil {
			t.Fatalf("Configure: %v", err)
		}
		gitconfigPath := filepath.Join(configRoot, ".gitconfig")
		original := []byte("[user]\n\tname = Keep Me\n")
		if err := os.WriteFile(gitconfigPath, original, 0o600); err != nil {
			t.Fatalf("seed gitconfig: %v", err)
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
			t.Fatalf("ApplyConfig: %v", err)
		}
		if err := service.Uninstall(id); err != nil {
			t.Fatalf("Uninstall: %v", err)
		}
		if _, err := os.Stat(gitconfigPath); err != nil {
			t.Fatalf("uninstall should not remove user gitconfig: %v", err)
		}
		restored, err := service.RestoreConfig(context.Background(), id, "", false)
		if err != nil {
			t.Fatalf("RestoreConfig after uninstall: %v", err)
		}
		if len(restored.Files) != 1 || !restored.Files[0].Restored || !restored.Files[0].RestoredOriginal {
			t.Fatalf("unexpected restore after uninstall: %+v", restored)
		}
		if current, _ := os.ReadFile(gitconfigPath); string(current) != string(original) {
			t.Fatalf("restore after uninstall mismatch: %q", current)
		}
	})
}

func TestPluginConfigGitClonePreservesOtherPluginBlock(t *testing.T) {
	service, configRoot := newPluginConfigTestService(t)
	packageDir := buildPluginPackage(t, "git-clone", "git-clone")
	const id = "linkpilot.git-clone"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	if _, err := service.Configure(id, map[string]any{"acceleration_prefix": "https://proxy.example/"}); err != nil {
		t.Fatalf("Configure: %v", err)
	}
	otherBlock := wrapGitConfigManagedBlock("linkpilot.other-plugin", "[url \"https://other.example/\"]\n\tinsteadOf = https://gitlab.com/\n")
	gitconfigPath := filepath.Join(configRoot, ".gitconfig")
	seed := "[user]\n\tname = Keep\n" + otherBlock
	if err := os.WriteFile(gitconfigPath, []byte(seed), 0o600); err != nil {
		t.Fatalf("seed gitconfig: %v", err)
	}
	if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
		t.Fatalf("ApplyConfig: %v", err)
	}
	if current, _ := os.ReadFile(gitconfigPath); !strings.Contains(string(current), otherBlock) {
		t.Fatalf("other plugin block was lost: %q", current)
	}
	if _, err := service.RestoreConfig(context.Background(), id, "", false); err != nil {
		t.Fatalf("RestoreConfig: %v", err)
	}
	if current, _ := os.ReadFile(gitconfigPath); string(current) != seed {
		t.Fatalf("restore affected other plugin block or seed content:\nwant %q\ngot  %q", seed, current)
	}
}
