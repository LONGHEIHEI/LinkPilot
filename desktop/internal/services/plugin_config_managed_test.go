package services

import (
	"bytes"
	"context"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestManagedConfigMergePreservesBytesAndHandlesMultipleBlocks(t *testing.T) {
	const (
		idA = "linkpilot.a"
		idB = "linkpilot.b"
	)
	// CRLF file without a trailing newline: insertion adds one CRLF separator
	// and the block uses CRLF; removal restores the exact original bytes.
	crlfOriginal := []byte("registry=https://user.example/\r\nsave-exact=true")
	mergeCRLF, err := mergeManagedConfigTarget(pluginConfigTargetNpmRC, "~/.npmrc", crlfOriginal, true, idA, "fund=false\n")
	if err != nil {
		t.Fatalf("merge CRLF: %v", err)
	}
	if mergeCRLF.BlockFound || !mergeCRLF.InsertedSeparator {
		t.Fatalf("unexpected CRLF merge flags: %+v", mergeCRLF)
	}
	wantCRLFBlock := wrapManagedBlock(idA, "fund=false\n", "\r\n")
	if !bytes.Equal(mergeCRLF.Block, wantCRLFBlock) {
		t.Fatalf("unexpected CRLF block:\nwant %q\ngot  %q", wantCRLFBlock, mergeCRLF.Block)
	}
	wantCRLF := append(append([]byte(nil), crlfOriginal...), []byte("\r\n")...)
	wantCRLF = append(wantCRLF, wantCRLFBlock...)
	if !bytes.Equal(mergeCRLF.Desired, wantCRLF) {
		t.Fatalf("unexpected CRLF merge:\nwant %q\ngot  %q", wantCRLF, mergeCRLF.Desired)
	}
	if bytes.Contains(bytes.ReplaceAll(mergeCRLF.Desired, []byte("\r\n"), nil), []byte("\n")) {
		t.Fatalf("CRLF merge introduced bare LF: %q", mergeCRLF.Desired)
	}
	blocks, err := parseManagedBlocks(mergeCRLF.Desired, "~/.npmrc")
	if err != nil || len(blocks) != 1 {
		t.Fatalf("parse merged CRLF blocks: blocks=%+v err=%v", blocks, err)
	}
	blockA, found := findManagedBlockIn(blocks, idA)
	if !found {
		t.Fatal("merged block not found")
	}
	restored := removeManagedBlockAt(mergeCRLF.Desired, blockA, mergeCRLF.InsertedSeparator)
	if !bytes.Equal(restored, crlfOriginal) {
		t.Fatalf("CRLF removal did not restore exact bytes: want %q got %q", crlfOriginal, restored)
	}

	// Existing trailing newline means no separator. A second plugin's block is
	// preserved when the first plugin updates its own block.
	original := []byte("registry=https://user.example/\n")
	mergedA, err := mergeManagedConfigTarget(pluginConfigTargetNpmRC, "~/.npmrc", original, true, idA, "fund=false\n")
	if err != nil {
		t.Fatalf("merge A: %v", err)
	}
	if mergedA.InsertedSeparator || !bytes.Equal(mergedA.Desired, append(append([]byte(nil), original...), mergedA.Block...)) {
		t.Fatalf("unexpected trailing-newline merge: %q", mergedA.Desired)
	}
	mergedB, err := mergeManagedConfigTarget(pluginConfigTargetNpmRC, "~/.npmrc", mergedA.Desired, true, idB, "audit=false\n")
	if err != nil {
		t.Fatalf("merge B: %v", err)
	}
	if mergedB.BlockFound || len(mergedB.Conflicts) != 0 {
		t.Fatalf("unexpected B merge: %+v", mergedB)
	}
	if !bytes.Contains(mergedB.Desired, mergedA.Block) || !bytes.Contains(mergedB.Desired, mergedB.Block) {
		t.Fatalf("merge B lost blocks: %q", mergedB.Desired)
	}
	updatedA, err := mergeManagedConfigTarget(pluginConfigTargetNpmRC, "~/.npmrc", mergedB.Desired, true, idA, "fund=true\n")
	if err != nil {
		t.Fatalf("update A: %v", err)
	}
	if !updatedA.BlockFound || len(updatedA.Conflicts) != 0 {
		t.Fatalf("unexpected update A: %+v", updatedA)
	}
	if bytes.Count(updatedA.Desired, []byte(gitConfigBlockBeginPrefix+idA+gitConfigBlockBeginSuffix)) != 1 {
		t.Fatalf("update A duplicated block: %q", updatedA.Desired)
	}
	if !bytes.Contains(updatedA.Desired, mergedB.Block) || !bytes.Contains(updatedA.Desired, updatedA.Block) {
		t.Fatalf("update A lost B block: %q", updatedA.Desired)
	}
	if !bytes.HasPrefix(updatedA.Desired, original) {
		t.Fatalf("update A altered user bytes: %q", updatedA.Desired)
	}
	blocks, err = parseManagedBlocks(updatedA.Desired, "~/.npmrc")
	if err != nil || len(blocks) != 2 {
		t.Fatalf("expected two managed blocks, blocks=%+v err=%v", blocks, err)
	}
	blockB, found := findManagedBlockIn(blocks, idB)
	if !found {
		t.Fatal("B block not found")
	}
	withoutB := removeManagedBlockAt(updatedA.Desired, blockB, false)
	wantWithoutB := append(append([]byte(nil), original...), updatedA.Block...)
	if !bytes.Equal(withoutB, wantWithoutB) {
		t.Fatalf("removing B changed A/user content: want %q got %q", wantWithoutB, withoutB)
	}
}

func TestManagedConfigFormatConflictsAndValidation(t *testing.T) {
	t.Run("npmrc", func(t *testing.T) {
		conflict, err := mergeManagedConfigTarget(pluginConfigTargetNpmRC, "~/.npmrc", []byte("registry=https://user.example/\n"), true, "linkpilot.a", "registry=https://plugin.example/\n")
		if err != nil {
			t.Fatalf("merge npmrc conflict: %v", err)
		}
		if len(conflict.Conflicts) != 1 || len(conflict.Warnings) != 0 {
			t.Fatalf("unexpected npmrc conflicts: %+v", conflict)
		}
		if !strings.Contains(conflict.Conflicts[0], "registry") || strings.Contains(conflict.Conflicts[0], "user.example") || strings.Contains(conflict.Conflicts[0], "plugin.example") {
			t.Fatalf("conflict message leaked values: %q", conflict.Conflicts[0])
		}
		same, err := mergeManagedConfigTarget(pluginConfigTargetNpmRC, "~/.npmrc", []byte("registry=https://plugin.example/\n"), true, "linkpilot.a", "registry=https://plugin.example/\n")
		if err != nil {
			t.Fatalf("merge npmrc same value: %v", err)
		}
		if len(same.Conflicts) != 0 || len(same.Warnings) != 1 || !strings.Contains(same.Warnings[0], "registry") {
			t.Fatalf("unexpected npmrc same-value warning: %+v", same)
		}
		if !bytes.HasPrefix(same.Desired, []byte("registry=https://plugin.example/\n")) {
			t.Fatalf("npmrc warning merge altered user line: %q", same.Desired)
		}
		if err := validateManagedConfigBody(pluginConfigTargetNpmRC, "not-a-key-value\n"); err == nil || !strings.Contains(err.Error(), "npmrc") {
			t.Fatalf("expected invalid npmrc body error, got %v", err)
		}
		if err := validateManagedConfigBody(pluginConfigTargetNpmRC, "registry=a\nregistry=b\n"); err == nil || !strings.Contains(err.Error(), "重复键") {
			t.Fatalf("expected conflicting duplicate npmrc body error, got %v", err)
		}
	})

	t.Run("pip ini", func(t *testing.T) {
		ok, err := mergeManagedConfigTarget(pluginConfigTargetPipConf, "pip.conf", []byte("[install]\nno-deps = true\n"), true, "linkpilot.p", "[global]\nindex-url = https://a.example/simple\n")
		if err != nil || len(ok.Conflicts) != 0 {
			t.Fatalf("valid pip merge: %+v err=%v", ok, err)
		}
		if !bytes.Contains(ok.Desired, []byte("[install]\nno-deps = true\n")) || !bytes.Contains(ok.Desired, ok.Block) {
			t.Fatalf("pip merge lost content: %q", ok.Desired)
		}
		conflict, err := mergeManagedConfigTarget(pluginConfigTargetPipConf, "pip.conf", []byte("[global]\nno-cache-dir = true\n"), true, "linkpilot.p", "[global]\nindex-url = https://a.example/simple\n")
		if err != nil || len(conflict.Conflicts) != 1 || !strings.Contains(conflict.Conflicts[0], "[global]") {
			t.Fatalf("pip duplicate section conflict: %+v err=%v", conflict, err)
		}
		for name, existing := range map[string]string{
			"duplicate option":       "[global]\nno-cache-dir = true\nno-cache-dir = false\n",
			"duplicate section":      "[global]\na = 1\n[global]\nb = 2\n",
			"invalid header":         "[global\na = 1\n",
			"option without section": "a = 1\n",
		} {
			if _, err := mergeManagedConfigTarget(pluginConfigTargetPipConf, "pip.conf", []byte(existing), true, "linkpilot.p", "[global]\nindex-url = https://a.example/simple\n"); err == nil {
				t.Fatalf("%s: expected structural error", name)
			}
		}
		if err := validateManagedConfigBody(pluginConfigTargetPipConf, "[global]\na = 1\n[global]\nb = 2\n"); err == nil || !strings.Contains(err.Error(), "重复") {
			t.Fatalf("expected duplicate pip body error, got %v", err)
		}
	})

	t.Run("toml uv", func(t *testing.T) {
		uvBody := "[[index]]\nurl = \"https://plugin.example/simple\"\ndefault = true\n"
		repeated, err := mergeManagedConfigTarget(pluginConfigTargetUVToml, "uv.toml", []byte("[[index]]\nurl = \"https://user.example/simple\"\n"), true, "linkpilot.p", uvBody)
		if err != nil || len(repeated.Conflicts) != 0 {
			t.Fatalf("repeated uv array table should merge: %+v err=%v", repeated, err)
		}
		defaultConflict, err := mergeManagedConfigTarget(pluginConfigTargetUVToml, "uv.toml", []byte("[[index]]\nurl = \"https://user.example/simple\"\ndefault = true\n"), true, "linkpilot.p", uvBody)
		if err != nil || len(defaultConflict.Conflicts) != 1 || !strings.Contains(defaultConflict.Conflicts[0], "default = true") {
			t.Fatalf("uv duplicate default conflict: %+v err=%v", defaultConflict, err)
		}
		tableClash, err := mergeManagedConfigTarget(pluginConfigTargetUVToml, "uv.toml", []byte("[index]\nurl = \"https://user.example/simple\"\n"), true, "linkpilot.p", uvBody)
		if err != nil || len(tableClash.Conflicts) == 0 {
			t.Fatalf("uv normal/array table clash should conflict: %+v err=%v", tableClash, err)
		}
		if _, err := mergeManagedConfigTarget(pluginConfigTargetUVToml, "uv.toml", []byte("[project]\nname = \"a\"\nname = \"b\"\n"), true, "linkpilot.p", uvBody); err == nil || !strings.Contains(err.Error(), "重复") {
			t.Fatalf("expected duplicate TOML key error, got %v", err)
		}
		if err := validateManagedConfigBody(pluginConfigTargetUVToml, "[[index]\nurl = \"x\"\n"); err == nil {
			t.Fatal("expected invalid TOML body error")
		}
	})

	t.Run("toml cargo", func(t *testing.T) {
		cargoBody := "[source.crates-io]\nreplace-with = \"linkpilot-mirror\"\n\n[source.linkpilot-mirror]\nregistry = \"https://crates.example/index/\"\n"
		ok, err := mergeManagedConfigTarget(pluginConfigTargetCargoConfig, "config.toml", []byte("[net]\noffline = true\n"), true, "linkpilot.p", cargoBody)
		if err != nil || len(ok.Conflicts) != 0 {
			t.Fatalf("valid cargo merge: %+v err=%v", ok, err)
		}
		conflict, err := mergeManagedConfigTarget(pluginConfigTargetCargoConfig, "config.toml", []byte("[source.crates-io]\nreplace-with = \"user-mirror\"\n"), true, "linkpilot.p", cargoBody)
		if err != nil || len(conflict.Conflicts) == 0 || !strings.Contains(strings.Join(conflict.Conflicts, " "), "[source.crates-io]") {
			t.Fatalf("cargo duplicate table conflict: %+v err=%v", conflict, err)
		}
		if _, err := mergeManagedConfigTarget(pluginConfigTargetCargoConfig, "config.toml", []byte("[net]\noffline = true\n[net]\nretry = false\n"), true, "linkpilot.p", cargoBody); err == nil || !strings.Contains(err.Error(), "重复") {
			t.Fatalf("expected duplicate TOML table error, got %v", err)
		}
		if err := validateManagedConfigBody(pluginConfigTargetCargoConfig, "[source.crates-io]\na = 1\n[source.crates-io]\nb = 2\n"); err == nil {
			t.Fatal("expected duplicate TOML body table error")
		}
		// Table-looking lines inside a multiline string are not headers.
		current := []byte("[project]\nname = \"demo\"\nreadme = \"\"\"\n[source.crates-io]\n\"\"\"\n")
		multiline, err := mergeManagedConfigTarget(pluginConfigTargetCargoConfig, "config.toml", current, true, "linkpilot.p", cargoBody)
		if err != nil || len(multiline.Conflicts) != 0 {
			t.Fatalf("multiline string confused TOML parser: %+v err=%v", multiline, err)
		}
	})
}

func TestPluginConfigManagedBlockLifecycle(t *testing.T) {
	packageDir := buildPluginPackage(t, "npm-registry", "npm-registry")
	const id = "linkpilot.npm-registry"

	t.Run("preserves user edits around block and restores", func(t *testing.T) {
		service, configRoot := newPluginConfigTestService(t)
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		npmrcPath := filepath.Join(configRoot, ".npmrc")
		original := []byte("# user comment\r\nlegacy-peer-deps=true\r\n")
		if err := os.WriteFile(npmrcPath, original, 0o600); err != nil {
			t.Fatalf("seed npmrc: %v", err)
		}
		block := wrapManagedBlock(id, "registry=https://registry.npmmirror.com/\n", "\r\n")
		preview, err := service.PreviewConfig(context.Background(), id)
		if err != nil {
			t.Fatalf("PreviewConfig: %v", err)
		}
		if len(preview.Files) != 1 || preview.Files[0].Content != string(block) || len(preview.Files[0].Conflicts) != 0 {
			t.Fatalf("unexpected preview: %+v", preview)
		}
		applied, err := service.ApplyConfig(context.Background(), id, false)
		if err != nil {
			t.Fatalf("ApplyConfig: %v", err)
		}
		if len(applied.Files) != 1 || !applied.Files[0].Changed || !applied.Files[0].BackupCreated {
			t.Fatalf("unexpected apply result: %+v", applied)
		}
		current, err := os.ReadFile(npmrcPath)
		if err != nil {
			t.Fatalf("read applied: %v", err)
		}
		if !bytes.Equal(current, append(append([]byte(nil), original...), block...)) {
			t.Fatalf("CRLF merged file mismatch: %q", current)
		}
		rawState, err := os.ReadFile(service.configStatePath(id))
		if err != nil {
			t.Fatalf("read state: %v", err)
		}
		var state pluginConfigState
		if err := json.Unmarshal(rawState, &state); err != nil {
			t.Fatalf("decode state: %v", err)
		}
		record := state.Targets["npmrc"]
		if !record.ManagedBlock || record.BlockDigest != pluginConfigDigest(block) {
			t.Fatalf("unexpected managed record: %+v", record)
		}

		edited := append([]byte("# user added before\r\n"), current...)
		edited = append(edited, []byte("# user added after\r\n")...)
		if err := os.WriteFile(npmrcPath, edited, 0o600); err != nil {
			t.Fatalf("edit npmrc: %v", err)
		}
		previewEdited, err := service.PreviewConfig(context.Background(), id)
		if err != nil {
			t.Fatalf("PreviewConfig edited: %v", err)
		}
		if previewEdited.Files[0].Status != "applied" || previewEdited.Files[0].DiffersFromCurrent {
			t.Fatalf("edits outside block should not drift: %+v", previewEdited.Files[0])
		}
		again, err := service.ApplyConfig(context.Background(), id, false)
		if err != nil {
			t.Fatalf("ApplyConfig edited: %v", err)
		}
		if again.Files[0].Changed || again.Files[0].BackupCreated {
			t.Fatalf("expected no-op apply with outside-block edits: %+v", again)
		}
		restored, err := service.RestoreConfig(context.Background(), id, "npmrc", false)
		if err != nil {
			t.Fatalf("RestoreConfig edited: %v", err)
		}
		if len(restored.Files) != 1 || !restored.Files[0].Restored || restored.Files[0].RestoredOriginal || restored.Files[0].RemovedFile {
			t.Fatalf("unexpected restore result: %+v", restored)
		}
		wantRestored := append([]byte("# user added before\r\n"), original...)
		wantRestored = append(wantRestored, []byte("# user added after\r\n")...)
		current, err = os.ReadFile(npmrcPath)
		if err != nil || !bytes.Equal(current, wantRestored) {
			t.Fatalf("restore did not preserve user edits: want %q got %q err=%v", wantRestored, current, err)
		}
		if _, err := os.Stat(service.configBackupPath(id, "npmrc")); !os.IsNotExist(err) {
			t.Fatalf("backup should be removed after restore: %v", err)
		}
	})

	t.Run("created file removed only when remaining content is whitespace", func(t *testing.T) {
		service, configRoot := newPluginConfigTestService(t)
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		npmrcPath := filepath.Join(configRoot, ".npmrc")
		if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
			t.Fatalf("ApplyConfig create: %v", err)
		}
		created, err := os.ReadFile(npmrcPath)
		if err != nil || !bytes.Contains(created, []byte(gitConfigBlockBeginPrefix+id)) {
			t.Fatalf("created file missing block: %q err=%v", created, err)
		}
		// User content added after the block keeps the file.
		withUser := append(append([]byte(nil), created...), []byte("legacy-peer-deps=true\n")...)
		if err := os.WriteFile(npmrcPath, withUser, 0o600); err != nil {
			t.Fatalf("write user content: %v", err)
		}
		restored, err := service.RestoreConfig(context.Background(), id, "npmrc", false)
		if err != nil {
			t.Fatalf("RestoreConfig content: %v", err)
		}
		if len(restored.Files) != 1 || !restored.Files[0].Restored || restored.Files[0].RemovedFile || restored.Files[0].RestoredOriginal {
			t.Fatalf("unexpected content restore: %+v", restored)
		}
		if current, err := os.ReadFile(npmrcPath); err != nil || string(current) != "legacy-peer-deps=true\n" {
			t.Fatalf("user content not preserved: %q err=%v", current, err)
		}

		// Fresh created file with only whitespace outside the block is deleted.
		if err := os.Remove(npmrcPath); err != nil {
			t.Fatalf("remove npmrc: %v", err)
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
			t.Fatalf("ApplyConfig recreate: %v", err)
		}
		created, err = os.ReadFile(npmrcPath)
		if err != nil {
			t.Fatalf("read recreated: %v", err)
		}
		if err := os.WriteFile(npmrcPath, append(created, []byte(" \t\n\n")...), 0o600); err != nil {
			t.Fatalf("append whitespace: %v", err)
		}
		restored, err = service.RestoreConfig(context.Background(), id, "npmrc", false)
		if err != nil {
			t.Fatalf("RestoreConfig whitespace: %v", err)
		}
		if len(restored.Files) != 1 || !restored.Files[0].Restored || !restored.Files[0].RemovedFile || restored.Files[0].RestoredOriginal {
			t.Fatalf("unexpected whitespace restore: %+v", restored)
		}
		if _, err := os.Stat(npmrcPath); !os.IsNotExist(err) {
			t.Fatalf("whitespace-only created file should be removed: %v", err)
		}
	})

	t.Run("tamper and missing block require force", func(t *testing.T) {
		service, configRoot := newPluginConfigTestService(t)
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		npmrcPath := filepath.Join(configRoot, ".npmrc")
		original := []byte("legacy-peer-deps=true\n")
		if err := os.WriteFile(npmrcPath, original, 0o600); err != nil {
			t.Fatalf("seed npmrc: %v", err)
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
			t.Fatalf("ApplyConfig: %v", err)
		}
		applied, err := os.ReadFile(npmrcPath)
		if err != nil {
			t.Fatalf("read applied: %v", err)
		}
		tampered := bytes.ReplaceAll(applied, []byte("registry.npmmirror.com"), []byte("evil.example"))
		if err := os.WriteFile(npmrcPath, tampered, 0o600); err != nil {
			t.Fatalf("tamper npmrc: %v", err)
		}
		preview, err := service.PreviewConfig(context.Background(), id)
		if err != nil {
			t.Fatalf("PreviewConfig tampered: %v", err)
		}
		if preview.Files[0].Status != "drifted" {
			t.Fatalf("tampered block should be drifted: %+v", preview.Files[0])
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err == nil || !strings.Contains(err.Error(), "强制") {
			t.Fatalf("expected forced apply error, got %v", err)
		}
		if _, err := service.RestoreConfig(context.Background(), id, "npmrc", false); err == nil || !strings.Contains(err.Error(), "强制") {
			t.Fatalf("expected forced restore error, got %v", err)
		}
		if current, _ := os.ReadFile(npmrcPath); !bytes.Equal(current, tampered) {
			t.Fatalf("rejected force paths changed file: %q", current)
		}
		repaired, err := service.ApplyConfig(context.Background(), id, true)
		if err != nil || !repaired.Files[0].Changed {
			t.Fatalf("forced repair apply: %+v err=%v", repaired, err)
		}
		if current, _ := os.ReadFile(npmrcPath); !bytes.Equal(current, applied) {
			t.Fatalf("forced apply did not repair block: %q", current)
		}
		if backup, err := os.ReadFile(service.configBackupPath(id, "npmrc")); err != nil || !bytes.Equal(backup, original) {
			t.Fatalf("forced repair damaged backup: %q err=%v", backup, err)
		}

		// Missing block also requires force; forced restore restores the original
		// backup baseline because the block is gone.
		if err := os.WriteFile(npmrcPath, original, 0o600); err != nil {
			t.Fatalf("write original without block: %v", err)
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err == nil || !strings.Contains(err.Error(), "强制") {
			t.Fatalf("expected missing-block apply error, got %v", err)
		}
		if _, err := service.RestoreConfig(context.Background(), id, "npmrc", false); err == nil || !strings.Contains(err.Error(), "强制") {
			t.Fatalf("expected missing-block restore error, got %v", err)
		}
		restored, err := service.RestoreConfig(context.Background(), id, "npmrc", true)
		if err != nil {
			t.Fatalf("forced restore missing block: %v", err)
		}
		if len(restored.Files) != 1 || !restored.Files[0].Restored || !restored.Files[0].RestoredOriginal {
			t.Fatalf("unexpected forced missing-block restore: %+v", restored)
		}
		if current, _ := os.ReadFile(npmrcPath); !bytes.Equal(current, original) {
			t.Fatalf("forced missing-block restore wrong: %q", current)
		}
	})

	t.Run("same value warns and different value conflicts even with force", func(t *testing.T) {
		service, configRoot := newPluginConfigTestService(t)
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		npmrcPath := filepath.Join(configRoot, ".npmrc")
		sameOriginal := []byte("registry=https://registry.npmmirror.com/\n")
		if err := os.WriteFile(npmrcPath, sameOriginal, 0o600); err != nil {
			t.Fatalf("seed matching npmrc: %v", err)
		}
		preview, err := service.PreviewConfig(context.Background(), id)
		if err != nil {
			t.Fatalf("PreviewConfig same value: %v", err)
		}
		if len(preview.Files[0].Conflicts) != 0 || len(preview.Files[0].Warnings) != 1 {
			t.Fatalf("expected warning only: %+v", preview.Files[0])
		}
		if _, err := service.ApplyConfig(context.Background(), id, false); err != nil {
			t.Fatalf("warning should not block apply: %v", err)
		}
		restored, err := service.RestoreConfig(context.Background(), id, "npmrc", false)
		if err != nil || !restored.Files[0].RestoredOriginal {
			t.Fatalf("restore after warning apply: %+v err=%v", restored, err)
		}
		if current, _ := os.ReadFile(npmrcPath); !bytes.Equal(current, sameOriginal) {
			t.Fatalf("warning apply/restore changed user line: %q", current)
		}

		conflicting := []byte("registry=https://user.example/\n")
		if err := os.WriteFile(npmrcPath, conflicting, 0o600); err != nil {
			t.Fatalf("seed conflicting npmrc: %v", err)
		}
		preview, err = service.PreviewConfig(context.Background(), id)
		if err != nil {
			t.Fatalf("PreviewConfig conflict: %v", err)
		}
		if len(preview.Files[0].Conflicts) != 1 || strings.Contains(preview.Files[0].Conflicts[0], "user.example") {
			t.Fatalf("unexpected conflict preview: %+v", preview.Files[0])
		}
		for _, force := range []bool{false, true} {
			if _, err := service.ApplyConfig(context.Background(), id, force); err == nil || !strings.Contains(err.Error(), "冲突") {
				t.Fatalf("force=%v: expected format conflict error, got %v", force, err)
			}
		}
		if current, _ := os.ReadFile(npmrcPath); !bytes.Equal(current, conflicting) {
			t.Fatalf("conflicting apply changed file: %q", current)
		}
		if _, err := os.Stat(service.configBackupPath(id, "npmrc")); !os.IsNotExist(err) {
			t.Fatalf("conflicting apply should not create backup: %v", err)
		}
		state, err := service.loadConfigState(id)
		if err != nil {
			t.Fatalf("load state after conflict: %v", err)
		}
		if _, managed := state.Targets["npmrc"]; managed {
			t.Fatalf("conflicting apply should not record target: %+v", state.Targets)
		}
	})
}

func writeLegacyConfigRecord(t *testing.T, service *PluginService, id, target string, record pluginConfigManaged, backup []byte) {
	t.Helper()
	state := pluginConfigState{
		Version: pluginConfigStateVersion,
		Targets: map[string]pluginConfigManaged{target: record},
	}
	data, err := json.MarshalIndent(state, "", "  ")
	if err != nil {
		t.Fatalf("marshal legacy state: %v", err)
	}
	statePath := service.configStatePath(id)
	if err := os.MkdirAll(filepath.Dir(statePath), 0o755); err != nil {
		t.Fatalf("mkdir state dir: %v", err)
	}
	if err := os.WriteFile(statePath, append(data, '\n'), 0o600); err != nil {
		t.Fatalf("write legacy state: %v", err)
	}
	if record.OriginalExisted {
		backupPath := service.configBackupPath(id, target)
		if err := os.MkdirAll(filepath.Dir(backupPath), 0o755); err != nil {
			t.Fatalf("mkdir backup dir: %v", err)
		}
		if err := os.WriteFile(backupPath, backup, 0o600); err != nil {
			t.Fatalf("write legacy backup: %v", err)
		}
	}
}

func TestPluginConfigLegacyRecordsRestoreAndMigration(t *testing.T) {
	const legacyID = "linkpilot.legacy-config"

	t.Run("legacy restore original and created file", func(t *testing.T) {
		for _, originalExisted := range []bool{true, false} {
			service, configRoot := newPluginConfigTestService(t)
			npmrcPath := filepath.Join(configRoot, ".npmrc")
			applied := []byte("registry=https://legacy-applied.example/\n")
			original := []byte("legacy-peer-deps=true\n")
			if err := os.WriteFile(npmrcPath, applied, 0o600); err != nil {
				t.Fatalf("seed legacy applied file: %v", err)
			}
			record := pluginConfigManaged{
				AppliedDigest:   pluginConfigDigest(applied),
				OriginalExisted: originalExisted,
				AppliedAt:       "2025-01-01T00:00:00Z",
			}
			writeLegacyConfigRecord(t, service, legacyID, "npmrc", record, original)
			restored, err := service.RestoreConfig(context.Background(), legacyID, "npmrc", false)
			if err != nil {
				t.Fatalf("legacy RestoreConfig originalExisted=%v: %v", originalExisted, err)
			}
			if len(restored.Files) != 1 || !restored.Files[0].Restored {
				t.Fatalf("legacy restore result: %+v", restored)
			}
			if originalExisted {
				if !restored.Files[0].RestoredOriginal || restored.Files[0].RemovedFile {
					t.Fatalf("legacy original restore flags: %+v", restored.Files[0])
				}
				if current, _ := os.ReadFile(npmrcPath); !bytes.Equal(current, original) {
					t.Fatalf("legacy restore did not write original: %q", current)
				}
			} else {
				if restored.Files[0].RestoredOriginal || !restored.Files[0].RemovedFile {
					t.Fatalf("legacy created restore flags: %+v", restored.Files[0])
				}
				if _, err := os.Stat(npmrcPath); !os.IsNotExist(err) {
					t.Fatalf("legacy created file should be removed: %v", err)
				}
			}
			if _, err := os.Stat(service.configBackupPath(legacyID, "npmrc")); !os.IsNotExist(err) {
				t.Fatalf("legacy backup should be removed: %v", err)
			}
		}
	})

	t.Run("legacy apply migrates from backup baseline", func(t *testing.T) {
		packageDir := buildPluginPackage(t, "npm-registry", "npm-registry")
		service, configRoot := newPluginConfigTestService(t)
		const id = "linkpilot.npm-registry"
		if _, err := service.Install(packageDir); err != nil {
			t.Fatalf("Install: %v", err)
		}
		if _, err := service.Enable(id); err != nil {
			t.Fatalf("Enable: %v", err)
		}
		npmrcPath := filepath.Join(configRoot, ".npmrc")
		legacyApplied := []byte("registry=https://legacy-applied.example/\n")
		original := []byte("legacy-peer-deps=true\n")
		if err := os.WriteFile(npmrcPath, legacyApplied, 0o600); err != nil {
			t.Fatalf("seed legacy applied: %v", err)
		}
		record := pluginConfigManaged{
			AppliedDigest:   pluginConfigDigest(legacyApplied),
			OriginalExisted: true,
			AppliedAt:       "2025-01-01T00:00:00Z",
		}
		writeLegacyConfigRecord(t, service, id, "npmrc", record, original)
		migrated, err := service.ApplyConfig(context.Background(), id, false)
		if err != nil {
			t.Fatalf("legacy ApplyConfig migration: %v", err)
		}
		if len(migrated.Files) != 1 || !migrated.Files[0].Changed || migrated.Files[0].BackupCreated {
			t.Fatalf("unexpected migration apply result: %+v", migrated)
		}
		block := wrapManagedBlock(id, "registry=https://registry.npmmirror.com/\n", "\n")
		want := append(append([]byte(nil), original...), block...)
		current, err := os.ReadFile(npmrcPath)
		if err != nil || !bytes.Equal(current, want) {
			t.Fatalf("legacy migration did not merge from backup baseline: want %q got %q err=%v", want, current, err)
		}
		if backup, err := os.ReadFile(service.configBackupPath(id, "npmrc")); err != nil || !bytes.Equal(backup, original) {
			t.Fatalf("legacy migration damaged backup: %q err=%v", backup, err)
		}
		rawState, err := os.ReadFile(service.configStatePath(id))
		if err != nil {
			t.Fatalf("read migrated state: %v", err)
		}
		var state pluginConfigState
		if err := json.Unmarshal(rawState, &state); err != nil {
			t.Fatalf("decode migrated state: %v", err)
		}
		if migratedRecord := state.Targets["npmrc"]; !migratedRecord.ManagedBlock || migratedRecord.BlockDigest != pluginConfigDigest(block) {
			t.Fatalf("migration did not write managed record: %+v", migratedRecord)
		}
		restored, err := service.RestoreConfig(context.Background(), id, "npmrc", false)
		if err != nil || !restored.Files[0].Restored || !restored.Files[0].RestoredOriginal {
			t.Fatalf("restore migrated record: %+v err=%v", restored, err)
		}
		if current, _ := os.ReadFile(npmrcPath); !bytes.Equal(current, original) {
			t.Fatalf("migrated restore wrong: %q", current)
		}
	})
}

func TestPluginConfigFormatConflictNotBypassedByForce(t *testing.T) {
	packageDir := buildPluginPackage(t, "pkg-mirrors", "pkg-mirrors")
	service, configRoot := newPluginConfigTestService(t)
	const id = "linkpilot.pkg-mirrors"
	if _, err := service.Install(packageDir); err != nil {
		t.Fatalf("Install: %v", err)
	}
	if _, err := service.Enable(id); err != nil {
		t.Fatalf("Enable: %v", err)
	}
	seeds := map[string]string{
		"pip_conf":     "[global]\nno-cache-dir = true\n",
		"uv_toml":      "[[index]]\nurl = \"https://existing.example/simple\"\ndefault = true\n",
		"cargo_config": "[source.crates-io]\nreplace-with = \"existing-mirror\"\n",
	}
	for target, content := range seeds {
		path, _, err := resolvePluginConfigTargetPath(target, configRoot)
		if err != nil {
			t.Fatalf("resolve %s: %v", target, err)
		}
		if err := os.MkdirAll(filepath.Dir(path), 0o755); err != nil {
			t.Fatalf("mkdir %s dir: %v", target, err)
		}
		if err := os.WriteFile(path, []byte(content), 0o600); err != nil {
			t.Fatalf("seed %s: %v", target, err)
		}
	}
	preview, err := service.PreviewConfig(context.Background(), id)
	if err != nil {
		t.Fatalf("PreviewConfig conflicts: %v", err)
	}
	if len(preview.Files) != 3 {
		t.Fatalf("expected 3 preview files, got %+v", preview.Files)
	}
	for _, file := range preview.Files {
		if len(file.Conflicts) == 0 {
			t.Fatalf("expected format conflict for %s: %+v", file.Target, file)
		}
		if strings.Contains(strings.Join(file.Conflicts, " "), "existing") {
			t.Fatalf("conflict leaked existing config: %+v", file.Conflicts)
		}
	}
	for _, force := range []bool{false, true} {
		if _, err := service.ApplyConfig(context.Background(), id, force); err == nil || !strings.Contains(err.Error(), "冲突") {
			t.Fatalf("force=%v: expected format conflict error, got %v", force, err)
		}
	}
	for target, content := range seeds {
		path, _, _ := resolvePluginConfigTargetPath(target, configRoot)
		current, err := os.ReadFile(path)
		if err != nil || string(current) != content {
			t.Fatalf("%s changed despite conflict: %q err=%v", target, current, err)
		}
	}
	if _, err := os.Stat(service.configStatePath(id)); !os.IsNotExist(err) {
		t.Fatalf("conflict apply should not save state: %v", err)
	}
}
