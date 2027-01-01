package services

import (
	"bytes"
	"errors"
	"fmt"
	"regexp"
	"strings"
)

// Managed gitconfig blocks let a plugin propose [url "..."] insteadOf and
// pushInsteadOf rules without owning the user's ~/.gitconfig. The host wraps
// the plugin body with markers keyed by plugin ID, merges/replaces only that
// block, preserves every surrounding byte and removes only that block on
// restore.
const (
	gitConfigBlockBeginPrefix = "# >>> LinkPilot managed block: "
	gitConfigBlockEndPrefix   = "# <<< LinkPilot managed block: "
	gitConfigBlockBeginSuffix = " >>>"
	gitConfigBlockEndSuffix   = " <<<"
	gitConfigBlockWarning     = "# Do not edit this block manually; LinkPilot may replace or remove it."
)

var (
	gitConfigBlockBeginPattern = regexp.MustCompile(`^# >>> LinkPilot managed block: ([a-z0-9][a-z0-9._-]{1,62}[a-z0-9]) >>>$`)
	gitConfigBlockEndPattern   = regexp.MustCompile(`^# <<< LinkPilot managed block: ([a-z0-9][a-z0-9._-]{1,62}[a-z0-9]) <<<$`)
)

type gitConfigBlock struct {
	id    string
	start int
	end   int
}

func validManagedBlockID(id string) bool {
	if len(id) < 3 || len(id) > 64 || strings.Contains(id, "..") {
		return false
	}
	return gitConfigBlockBeginPattern.MatchString(gitConfigBlockBeginPrefix+id+gitConfigBlockBeginSuffix) &&
		gitConfigBlockEndPattern.MatchString(gitConfigBlockEndPrefix+id+gitConfigBlockEndSuffix)
}

// validateGitConfigManagedBody rejects plugin bodies that try to forge or
// terminate host managed block markers.
func validateGitConfigManagedBody(body string) error {
	for _, line := range strings.Split(body, "\n") {
		trimmed := strings.TrimLeft(strings.TrimRight(line, "\r"), " \t")
		if strings.HasPrefix(trimmed, gitConfigBlockBeginPrefix) || strings.HasPrefix(trimmed, gitConfigBlockEndPrefix) {
			return errors.New("配置块内容不能包含 LinkPilot 托管块标记行")
		}
	}
	return nil
}

// wrapGitConfigManagedBlock wraps a validated plugin body with the host markers
// for id. The returned text is exactly what preview shows as the managed block.
func wrapGitConfigManagedBlock(id, body string) string {
	normalized := strings.ReplaceAll(body, "\r\n", "\n")
	if !strings.HasSuffix(normalized, "\n") {
		normalized += "\n"
	}
	var builder strings.Builder
	builder.WriteString(gitConfigBlockBeginPrefix)
	builder.WriteString(id)
	builder.WriteString(gitConfigBlockBeginSuffix)
	builder.WriteString("\n")
	builder.WriteString(gitConfigBlockWarning)
	builder.WriteString("\n")
	builder.WriteString(normalized)
	builder.WriteString(gitConfigBlockEndPrefix)
	builder.WriteString(id)
	builder.WriteString(gitConfigBlockEndSuffix)
	builder.WriteString("\n")
	return builder.String()
}

// parseGitConfigManagedBlocks scans data for well-formed managed blocks. Any
// malformed, nested, unterminated, orphaned or duplicated marker is rejected.
func parseGitConfigManagedBlocks(data []byte) ([]gitConfigBlock, error) {
	blocks := make([]gitConfigBlock, 0, 2)
	seen := map[string]struct{}{}
	openID := ""
	openStart := 0
	offset := 0
	for offset < len(data) {
		newline := bytes.IndexByte(data[offset:], '\n')
		lineEnd := len(data)
		next := len(data)
		if newline >= 0 {
			lineEnd = offset + newline
			next = lineEnd + 1
		}
		rawLine := string(data[offset:lineEnd])
		line := strings.TrimSuffix(rawLine, "\r")
		trimmedLeft := strings.TrimLeft(line, " \t")
		isBegin := strings.HasPrefix(trimmedLeft, gitConfigBlockBeginPrefix)
		isEnd := strings.HasPrefix(trimmedLeft, gitConfigBlockEndPrefix)
		if isBegin {
			match := gitConfigBlockBeginPattern.FindStringSubmatch(line)
			if match == nil || !validManagedBlockID(match[1]) {
				return nil, fmt.Errorf("gitconfig 中的 LinkPilot 托管块起始标记无效（第 %d 字节附近）", offset)
			}
			if openID != "" {
				return nil, errors.New("gitconfig 中的 LinkPilot 托管块标记嵌套或重复")
			}
			openID = match[1]
			openStart = offset
		} else if isEnd {
			match := gitConfigBlockEndPattern.FindStringSubmatch(line)
			if match == nil || !validManagedBlockID(match[1]) {
				return nil, fmt.Errorf("gitconfig 中的 LinkPilot 托管块结束标记无效（第 %d 字节附近）", offset)
			}
			if openID == "" {
				return nil, errors.New("gitconfig 中的 LinkPilot 托管块缺少起始标记")
			}
			if match[1] != openID {
				return nil, errors.New("gitconfig 中的 LinkPilot 托管块标记不匹配")
			}
			if _, duplicate := seen[openID]; duplicate {
				return nil, fmt.Errorf("gitconfig 中插件 %s 的 LinkPilot 托管块重复", openID)
			}
			seen[openID] = struct{}{}
			blocks = append(blocks, gitConfigBlock{id: openID, start: openStart, end: next})
			openID = ""
		}
		offset = next
	}
	if openID != "" {
		return nil, fmt.Errorf("gitconfig 中插件 %s 的 LinkPilot 托管块缺少结束标记", openID)
	}
	return blocks, nil
}

func findGitConfigManagedBlock(data []byte, id string) (gitConfigBlock, bool, error) {
	blocks, err := parseGitConfigManagedBlocks(data)
	if err != nil {
		return gitConfigBlock{}, false, err
	}
	for _, block := range blocks {
		if block.id == id {
			return block, true, nil
		}
	}
	return gitConfigBlock{}, false, nil
}

// mergeGitConfigManagedBlock returns current with the host managed block for
// id inserted or replaced, preserving all bytes outside that block. The
// insertedSeparator result reports whether a newline was added before a newly
// inserted block so restore can remove it cleanly.
func mergeGitConfigManagedBlock(current []byte, exists bool, id, body string) (desired []byte, blockFound bool, insertedSeparator bool, err error) {
	wrapped := wrapGitConfigManagedBlock(id, body)
	block, found, err := findGitConfigManagedBlock(current, id)
	if err != nil {
		return nil, false, false, err
	}
	if found {
		desired = make([]byte, 0, len(current)-(block.end-block.start)+len(wrapped))
		desired = append(desired, current[:block.start]...)
		desired = append(desired, wrapped...)
		desired = append(desired, current[block.end:]...)
		return desired, true, false, nil
	}
	if !exists || len(current) == 0 {
		return []byte(wrapped), false, false, nil
	}
	desired = make([]byte, 0, len(current)+len(wrapped)+1)
	desired = append(desired, current...)
	if current[len(current)-1] != '\n' {
		desired = append(desired, '\n')
		insertedSeparator = true
	}
	desired = append(desired, wrapped...)
	return desired, false, insertedSeparator, nil
}

// removeGitConfigManagedBlock removes only the managed block for id from
// current, preserving all surrounding bytes and any user edits outside it. When
// insertedSeparator is true and the block is still at the end of the file, the
// newline added during insertion is removed as well.
func removeGitConfigManagedBlock(current []byte, id string, insertedSeparator bool) ([]byte, bool, error) {
	block, found, err := findGitConfigManagedBlock(current, id)
	if err != nil {
		return nil, false, err
	}
	if !found {
		return append([]byte(nil), current...), false, nil
	}
	start, end := block.start, block.end
	if insertedSeparator && start > 0 && current[start-1] == '\n' && end == len(current) {
		start--
	}
	result := make([]byte, 0, len(current)-(end-start))
	result = append(result, current[:start]...)
	result = append(result, current[end:]...)
	return result, true, nil
}
