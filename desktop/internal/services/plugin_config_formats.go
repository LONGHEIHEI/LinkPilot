package services

import (
	"bytes"
	"errors"
	"fmt"
	"sort"
	"strings"
)

// managedConfigMerge is the result of planning one managed-block merge for a
// non-git config.files target. Conflicts are format-level collisions with
// existing user content; they are reported in preview and block apply even
// when force is requested. None of the messages include existing config values
// because user files may contain credentials.
type managedConfigMerge struct {
	Desired           []byte
	Block             []byte
	BlockDigest       string
	BlockFound        bool
	InsertedSeparator bool
	Conflicts         []string
	Warnings          []string

	CurrentBlockFound  bool
	CurrentBlockDigest string
}

// mergeManagedConfigTarget prepares a format-aware managed block merge. current
// may be a reconstructed baseline for a legacy whole-file record; exists tells
// whether that baseline came from a real file. It never mutates current.
func mergeManagedConfigTarget(target, display string, current []byte, exists bool, id, body string) (managedConfigMerge, error) {
	if target == pluginConfigTargetGitConfig {
		return managedConfigMerge{}, errors.New("git_config 使用独立的托管块合并逻辑")
	}
	if err := validateManagedBlockBody(body); err != nil {
		return managedConfigMerge{}, err
	}
	blocks, err := parseManagedBlocks(current, display)
	if err != nil {
		return managedConfigMerge{}, err
	}
	block, found := findManagedBlockIn(blocks, id)
	eol := "\n"
	if found {
		eol = detectConfigEOL(current[block.start:block.end])
	} else if exists && len(current) > 0 {
		eol = detectConfigEOL(current)
	}
	wrapped := wrapManagedBlock(id, body, eol)
	merge := managedConfigMerge{
		Block:       wrapped,
		BlockDigest: pluginConfigDigest(wrapped),
		BlockFound:  found,
	}
	if found {
		merge.CurrentBlockFound = true
		merge.CurrentBlockDigest = pluginConfigDigest(current[block.start:block.end])
	}

	// Format conflicts are evaluated against user-owned content only. Other
	// plugins' managed blocks are preserved in the merged file but must not be
	// mistaken for user lines when checking whether our block can merge.
	userBase := stripManagedBlocks(current, blocks)
	conflicts, warnings, err := checkManagedConfigConflicts(target, display, userBase, body)
	if err != nil {
		return managedConfigMerge{}, err
	}
	merge.Conflicts = conflicts
	merge.Warnings = warnings

	switch {
	case found:
		merge.Desired = make([]byte, 0, len(current)-(block.end-block.start)+len(wrapped))
		merge.Desired = append(merge.Desired, current[:block.start]...)
		merge.Desired = append(merge.Desired, wrapped...)
		merge.Desired = append(merge.Desired, current[block.end:]...)
	case !exists || len(current) == 0:
		merge.Desired = append([]byte(nil), wrapped...)
	default:
		merge.Desired = make([]byte, 0, len(current)+len(wrapped)+len(eol))
		merge.Desired = append(merge.Desired, current...)
		if current[len(current)-1] != '\n' {
			merge.Desired = append(merge.Desired, []byte(eol)...)
			merge.InsertedSeparator = true
		}
		merge.Desired = append(merge.Desired, wrapped...)
	}
	if len(merge.Conflicts) == 0 {
		if err := validateMergedManagedConfig(target, display, merge.Desired); err != nil {
			return managedConfigMerge{}, err
		}
	}
	return merge, nil
}

func stripManagedBlocks(data []byte, blocks []gitConfigBlock) []byte {
	if len(blocks) == 0 {
		return data
	}
	result := make([]byte, 0, len(data))
	cursor := 0
	for _, block := range blocks {
		if block.start < cursor || block.end > len(data) || block.start > block.end {
			continue
		}
		result = append(result, data[cursor:block.start]...)
		cursor = block.end
	}
	result = append(result, data[cursor:]...)
	return result
}

func validateManagedConfigBody(target, content string) error {
	switch target {
	case pluginConfigTargetNpmRC:
		for lineIndex, raw := range strings.Split(content, "\n") {
			line := strings.TrimSpace(strings.TrimSuffix(raw, "\r"))
			if line == "" || strings.HasPrefix(line, "#") || strings.HasPrefix(line, ";") {
				continue
			}
			index := strings.IndexByte(line, '=')
			if index <= 0 || strings.TrimSpace(line[:index]) == "" {
				return fmt.Errorf("插件建议的 npmrc 配置第 %d 行不是有效的 key=value", lineIndex+1)
			}
		}
		_, _, err := checkNpmrcConflicts(nil, content)
		return err
	case pluginConfigTargetPipConf:
		_, err := parsePipConfDocument([]byte(content), "插件建议的 pip 配置")
		return err
	case pluginConfigTargetUVToml, pluginConfigTargetCargoConfig:
		_, err := parseTomlDocument([]byte(content), "插件建议的 TOML 配置")
		return err
	}
	return nil
}

func checkManagedConfigConflicts(target, display string, userBase []byte, body string) ([]string, []string, error) {
	switch target {
	case pluginConfigTargetNpmRC:
		return checkNpmrcConflicts(userBase, body)
	case pluginConfigTargetPipConf:
		return checkPipConfConflicts(userBase, body)
	case pluginConfigTargetUVToml, pluginConfigTargetCargoConfig:
		return checkTomlConflicts(display, userBase, body)
	default:
		return nil, nil, fmt.Errorf("不支持的配置目标：%s", target)
	}
}

func validateMergedManagedConfig(target, display string, desired []byte) error {
	switch target {
	case pluginConfigTargetPipConf:
		if _, err := parsePipConfDocument(desired, fmt.Sprintf("合并后的配置文件 %s", display)); err != nil {
			return err
		}
	case pluginConfigTargetUVToml, pluginConfigTargetCargoConfig:
		if _, err := parseTomlDocument(desired, fmt.Sprintf("合并后的配置文件 %s", display)); err != nil {
			return err
		}
	}
	return nil
}

// --- npmrc ---------------------------------------------------------------

type npmrcEntry struct {
	key   string
	value string
}

func parseNpmrcEntries(data []byte) []npmrcEntry {
	entries := make([]npmrcEntry, 0, 8)
	for _, raw := range strings.Split(string(data), "\n") {
		line := strings.TrimSpace(strings.TrimSuffix(raw, "\r"))
		if line == "" || strings.HasPrefix(line, "#") || strings.HasPrefix(line, ";") {
			continue
		}
		index := strings.IndexByte(line, '=')
		if index <= 0 {
			continue
		}
		key := strings.TrimSpace(line[:index])
		if key == "" {
			continue
		}
		entries = append(entries, npmrcEntry{key: key, value: strings.TrimSpace(line[index+1:])})
	}
	return entries
}

func checkNpmrcConflicts(userBase []byte, body string) ([]string, []string, error) {
	proposed := parseNpmrcEntries([]byte(body))
	proposedValues := make(map[string]string, len(proposed))
	order := make([]string, 0, len(proposed))
	for _, entry := range proposed {
		if previous, ok := proposedValues[entry.key]; ok {
			if previous != entry.value {
				return nil, nil, fmt.Errorf("npmrc 内容包含重复键 %s 且值不一致", entry.key)
			}
			continue
		}
		proposedValues[entry.key] = entry.value
		order = append(order, entry.key)
	}
	existingValues := make(map[string][]string, 4)
	for _, entry := range parseNpmrcEntries(userBase) {
		existingValues[entry.key] = append(existingValues[entry.key], entry.value)
	}
	var conflicts, warnings []string
	for _, key := range order {
		values := existingValues[key]
		if len(values) == 0 {
			continue
		}
		proposedValue := proposedValues[key]
		same := true
		for _, value := range values {
			if value != proposedValue {
				same = false
				break
			}
		}
		if same {
			warnings = append(warnings, fmt.Sprintf("npmrc 键 %s 在现有配置中已存在且值相同，宿主将保留原行", key))
		} else {
			conflicts = append(conflicts, fmt.Sprintf("npmrc 键 %s 在现有配置中已存在且值不同", key))
		}
	}
	return conflicts, warnings, nil
}

// --- pip INI -------------------------------------------------------------

// parsePipConfDocument parses the structural subset of INI used by pip
// configuration. Duplicate sections or options are rejected because merging a
// block into such a file would create ambiguous configuration.
func parsePipConfDocument(data []byte, label string) (map[string]map[string]string, error) {
	sections := make(map[string]map[string]string)
	current := ""
	for lineIndex, raw := range strings.Split(string(data), "\n") {
		lineNumber := lineIndex + 1
		line := strings.TrimSpace(strings.TrimSuffix(raw, "\r"))
		if line == "" || strings.HasPrefix(line, "#") || strings.HasPrefix(line, ";") {
			continue
		}
		if strings.HasPrefix(line, "[") {
			closeIndex := strings.IndexByte(line, ']')
			if closeIndex < 2 {
				return nil, fmt.Errorf("%s 第 %d 行的 section 头无效", label, lineNumber)
			}
			tail := strings.TrimSpace(line[closeIndex+1:])
			if tail != "" && !strings.HasPrefix(tail, "#") && !strings.HasPrefix(tail, ";") {
				return nil, fmt.Errorf("%s 第 %d 行的 section 头后包含多余内容", label, lineNumber)
			}
			name := strings.TrimSpace(line[1:closeIndex])
			if name == "" {
				return nil, fmt.Errorf("%s 第 %d 行的 section 名为空", label, lineNumber)
			}
			if _, duplicate := sections[name]; duplicate {
				return nil, fmt.Errorf("%s 第 %d 行包含重复的 section [%s]", label, lineNumber, name)
			}
			sections[name] = make(map[string]string)
			current = name
			continue
		}
		if current == "" {
			return nil, fmt.Errorf("%s 第 %d 行的选项不属于任何 section", label, lineNumber)
		}
		separator := strings.IndexAny(line, "=:")
		if separator <= 0 {
			return nil, fmt.Errorf("%s 第 %d 行的选项格式无效", label, lineNumber)
		}
		key := strings.TrimSpace(line[:separator])
		if key == "" {
			return nil, fmt.Errorf("%s 第 %d 行的选项名为空", label, lineNumber)
		}
		normalizedKey := strings.ToLower(key)
		options := sections[current]
		if _, duplicate := options[normalizedKey]; duplicate {
			return nil, fmt.Errorf("%s 第 %d 行包含重复的选项 %s", label, lineNumber, key)
		}
		options[normalizedKey] = strings.TrimSpace(line[separator+1:])
	}
	return sections, nil
}

func checkPipConfConflicts(userBase []byte, body string) ([]string, []string, error) {
	proposed, err := parsePipConfDocument([]byte(body), "插件建议的 pip 配置")
	if err != nil {
		return nil, nil, err
	}
	existing, err := parsePipConfDocument(userBase, "现有 pip 配置")
	if err != nil {
		return nil, nil, err
	}
	var conflicts []string
	names := make([]string, 0, len(proposed))
	for name := range proposed {
		names = append(names, name)
	}
	sort.Strings(names)
	for _, name := range names {
		if _, duplicate := existing[name]; duplicate {
			conflicts = append(conflicts, fmt.Sprintf("pip 配置节 [%s] 在现有配置中已存在（重复的 section）", name))
		}
	}
	return conflicts, nil, nil
}

// --- TOML (uv / cargo) ---------------------------------------------------

type tomlEntry struct {
	tablePathKey string
	tableDisplay string
	array        bool
	keySegments  []string
	keyDisplay   string
	fullPathKey  string
	fullDisplay  string
}

type tomlDocument struct {
	normalTables     map[string]string
	arrayPaths       map[string]string
	entries          []tomlEntry
	normalKeyPaths   map[string]string
	arrayDefaultTrue map[string]int
}

type tomlKeyValue struct {
	tablePathKey string
	tableDisplay string
	array        bool
	keySegments  []string
	keyDisplay   string
	fullPathKey  string
	fullDisplay  string
	boolTrue     bool
}

func parseTomlDocument(data []byte, label string) (*tomlDocument, error) {
	doc := &tomlDocument{
		normalTables:     make(map[string]string),
		arrayPaths:       make(map[string]string),
		normalKeyPaths:   make(map[string]string),
		arrayDefaultTrue: make(map[string]int),
	}
	var currentPath []string
	currentPathKey := ""
	currentDisplay := ""
	currentArray := false
	arrayEntryCounts := map[string]int{}
	var currentArrayKeys map[string]bool
	index := 0
	for {
		skipTomlWhitespaceAndComments(data, &index)
		if index >= len(data) {
			break
		}
		if data[index] == '[' {
			headerPos := index
			lineNumber := tomlLineNumber(data, headerPos)
			isArray := index+1 < len(data) && data[index+1] == '['
			if isArray {
				index += 2
			} else {
				index++
			}
			segments, err := parseTomlKeyPath(data, &index)
			if err != nil {
				return nil, fmt.Errorf("%s 第 %d 行：%w", label, lineNumber, err)
			}
			if index >= len(data) || data[index] != ']' {
				return nil, fmt.Errorf("%s 第 %d 行的 TOML 表头缺少 ]", label, lineNumber)
			}
			index++
			if isArray {
				if index >= len(data) || data[index] != ']' {
					return nil, fmt.Errorf("%s 第 %d 行的 TOML 数组表头缺少 ]]", label, lineNumber)
				}
				index++
			}
			if err := finishTomlLine(data, &index); err != nil {
				return nil, fmt.Errorf("%s 第 %d 行：%w", label, lineNumber, err)
			}
			pathKey := strings.Join(segments, "\x00")
			display := strings.Join(segments, ".")
			if isArray {
				if normalDisplay, clash := doc.normalTables[pathKey]; clash {
					return nil, fmt.Errorf("%s 第 %d 行的数组表 [[%s]] 与普通表 [%s] 冲突", label, lineNumber, display, normalDisplay)
				}
				if _, ok := doc.arrayPaths[pathKey]; !ok {
					doc.arrayPaths[pathKey] = display
				}
				arrayIndex := arrayEntryCounts[pathKey]
				arrayEntryCounts[pathKey] = arrayIndex + 1
				currentPath = append([]string(nil), segments...)
				currentPathKey = pathKey
				currentDisplay = display
				currentArray = true
				currentArrayKeys = make(map[string]bool)
			} else {
				if _, duplicate := doc.normalTables[pathKey]; duplicate {
					return nil, fmt.Errorf("%s 第 %d 行的 TOML 表 [%s] 重复", label, lineNumber, display)
				}
				if _, clash := doc.arrayPaths[pathKey]; clash {
					return nil, fmt.Errorf("%s 第 %d 行的 TOML 表 [%s] 与数组表冲突", label, lineNumber, display)
				}
				doc.normalTables[pathKey] = display
				currentPath = append([]string(nil), segments...)
				currentPathKey = pathKey
				currentDisplay = display
				currentArray = false
				currentArrayKeys = nil
			}
			continue
		}

		assignPos := index
		lineNumber := tomlLineNumber(data, assignPos)
		keySegments, err := parseTomlKeyPath(data, &index)
		if err != nil {
			return nil, fmt.Errorf("%s 第 %d 行：%w", label, lineNumber, err)
		}
		if index >= len(data) || data[index] != '=' {
			return nil, fmt.Errorf("%s 第 %d 行的 TOML 赋值缺少 =", label, lineNumber)
		}
		index++
		for index < len(data) && (data[index] == ' ' || data[index] == '\t') {
			index++
		}
		if index >= len(data) || data[index] == '\n' || data[index] == '\r' || data[index] == '#' {
			return nil, fmt.Errorf("%s 第 %d 行的 TOML 赋值缺少值", label, lineNumber)
		}
		boolTrue, err := parseTomlValue(data, &index)
		if err != nil {
			return nil, fmt.Errorf("%s 第 %d 行：%w", label, lineNumber, err)
		}
		if err := finishTomlLine(data, &index); err != nil {
			return nil, fmt.Errorf("%s 第 %d 行：%w", label, lineNumber, err)
		}
		keyDisplay := strings.Join(keySegments, ".")
		fullSegments := make([]string, 0, len(currentPath)+len(keySegments))
		fullSegments = append(fullSegments, currentPath...)
		fullSegments = append(fullSegments, keySegments...)
		fullPathKey := strings.Join(fullSegments, "\x00")
		entry := tomlKeyValue{
			tablePathKey: currentPathKey,
			tableDisplay: currentDisplay,
			array:        currentArray,
			keySegments:  keySegments,
			keyDisplay:   keyDisplay,
			fullPathKey:  fullPathKey,
			fullDisplay:  strings.Join(fullSegments, "."),
			boolTrue:     boolTrue,
		}
		if currentArray {
			if currentArrayKeys[fullPathKey] {
				return nil, fmt.Errorf("%s 第 %d 行的 TOML 数组表 [[%s]] 中键 %s 重复", label, lineNumber, currentDisplay, keyDisplay)
			}
			currentArrayKeys[fullPathKey] = true
			if len(keySegments) == 1 && keySegments[0] == "default" && boolTrue {
				doc.arrayDefaultTrue[currentPathKey]++
			}
		} else {
			if _, duplicate := doc.normalKeyPaths[fullPathKey]; duplicate {
				return nil, fmt.Errorf("%s 第 %d 行的 TOML 键 %s 重复", label, lineNumber, entry.fullDisplay)
			}
			doc.normalKeyPaths[fullPathKey] = entry.fullDisplay
		}
		doc.entries = append(doc.entries, tomlEntry{
			tablePathKey: entry.tablePathKey,
			tableDisplay: entry.tableDisplay,
			array:        entry.array,
			keySegments:  entry.keySegments,
			keyDisplay:   entry.keyDisplay,
			fullPathKey:  entry.fullPathKey,
			fullDisplay:  entry.fullDisplay,
		})
	}
	return doc, nil
}

func tomlLineNumber(data []byte, pos int) int {
	if pos > len(data) {
		pos = len(data)
	}
	return bytes.Count(data[:pos], []byte{'\n'}) + 1
}

func skipTomlWhitespaceAndComments(data []byte, index *int) {
	for *index < len(data) {
		switch data[*index] {
		case ' ', '\t', '\r', '\n':
			*index++
		case '#':
			for *index < len(data) && data[*index] != '\n' {
				*index++
			}
		default:
			return
		}
	}
}

func finishTomlLine(data []byte, index *int) error {
	for *index < len(data) && (data[*index] == ' ' || data[*index] == '\t' || data[*index] == '\r') {
		*index++
	}
	if *index < len(data) && data[*index] == '#' {
		for *index < len(data) && data[*index] != '\n' {
			*index++
		}
	}
	if *index < len(data) && data[*index] != '\n' {
		return errors.New("TOML 行内包含多余内容")
	}
	return nil
}

func parseTomlKeyPath(data []byte, index *int) ([]string, error) {
	segments := make([]string, 0, 3)
	for {
		for *index < len(data) && (data[*index] == ' ' || data[*index] == '\t') {
			*index++
		}
		if *index >= len(data) || data[*index] == '\n' || data[*index] == '\r' || data[*index] == '#' {
			return nil, errors.New("TOML 键或表名为空")
		}
		var segment string
		switch data[*index] {
		case '"', '\'':
			quote := data[*index]
			*index++
			var builder strings.Builder
			closed := false
			for *index < len(data) {
				character := data[*index]
				if quote == '"' && character == '\\' {
					if *index+1 >= len(data) {
						break
					}
					*index++
					escaped := data[*index]
					switch escaped {
					case 'n':
						builder.WriteByte('\n')
					case 't':
						builder.WriteByte('\t')
					default:
						builder.WriteByte(escaped)
					}
					*index++
					continue
				}
				if character == quote {
					*index++
					closed = true
					break
				}
				if character == '\n' || character == '\r' {
					return nil, errors.New("TOML 引号键不能跨行")
				}
				builder.WriteByte(character)
				*index++
			}
			if !closed {
				return nil, errors.New("TOML 引号键缺少结束引号")
			}
			segment = builder.String()
		default:
			start := *index
			for *index < len(data) {
				character := data[*index]
				if character == ' ' || character == '\t' || character == '\r' || character == '\n' ||
					character == '.' || character == '=' || character == ']' || character == '#' {
					break
				}
				*index++
			}
			if *index == start {
				return nil, errors.New("TOML 键名为空")
			}
			segment = string(data[start:*index])
		}
		if segment == "" {
			return nil, errors.New("TOML 键名为空")
		}
		segments = append(segments, segment)
		for *index < len(data) && (data[*index] == ' ' || data[*index] == '\t') {
			*index++
		}
		if *index < len(data) && data[*index] == '.' {
			*index++
			continue
		}
		return segments, nil
	}
}

func parseTomlValue(data []byte, index *int) (bool, error) {
	if *index >= len(data) {
		return false, errors.New("缺少 TOML 值")
	}
	switch data[*index] {
	case '"':
		if *index+2 < len(data) && data[*index+1] == '"' && data[*index+2] == '"' {
			return false, consumeTomlMultilineString(data, index)
		}
		return false, consumeTomlBasicString(data, index)
	case '\'':
		if *index+2 < len(data) && data[*index+1] == '\'' && data[*index+2] == '\'' {
			return false, consumeTomlMultilineString(data, index)
		}
		return false, consumeTomlLiteralString(data, index)
	case '[':
		*index++
		for {
			skipTomlWhitespaceAndComments(data, index)
			if *index >= len(data) {
				return false, errors.New("TOML 数组缺少 ]")
			}
			if data[*index] == ']' {
				*index++
				break
			}
			if _, err := parseTomlValue(data, index); err != nil {
				return false, err
			}
			skipTomlWhitespaceAndComments(data, index)
			if *index >= len(data) {
				return false, errors.New("TOML 数组缺少 ]")
			}
			if data[*index] == ',' {
				*index++
				continue
			}
			if data[*index] == ']' {
				*index++
				break
			}
			return false, errors.New("TOML 数组元素之间缺少逗号")
		}
		return false, nil
	case '{':
		*index++
		for {
			skipTomlWhitespaceAndComments(data, index)
			if *index >= len(data) {
				return false, errors.New("TOML 内联表缺少 }")
			}
			if data[*index] == '}' {
				*index++
				break
			}
			if _, err := parseTomlKeyPath(data, index); err != nil {
				return false, err
			}
			for *index < len(data) && (data[*index] == ' ' || data[*index] == '\t') {
				*index++
			}
			if *index >= len(data) || data[*index] != '=' {
				return false, errors.New("TOML 内联表键缺少 =")
			}
			*index++
			for *index < len(data) && (data[*index] == ' ' || data[*index] == '\t') {
				*index++
			}
			if _, err := parseTomlValue(data, index); err != nil {
				return false, err
			}
			skipTomlWhitespaceAndComments(data, index)
			if *index >= len(data) {
				return false, errors.New("TOML 内联表缺少 }")
			}
			if data[*index] == ',' {
				*index++
				continue
			}
			if data[*index] == '}' {
				*index++
				break
			}
			return false, errors.New("TOML 内联表元素之间缺少逗号")
		}
		return false, nil
	default:
		start := *index
		for *index < len(data) {
			character := data[*index]
			if character == '\n' || character == '\r' || character == '#' ||
				character == ',' || character == ']' || character == '}' {
				break
			}
			*index++
		}
		raw := strings.TrimSpace(string(data[start:*index]))
		if raw == "" {
			return false, errors.New("缺少 TOML 值")
		}
		return raw == "true", nil
	}
}

func consumeTomlBasicString(data []byte, index *int) error {
	*index++
	for *index < len(data) {
		character := data[*index]
		if character == '\\' {
			*index++
			if *index >= len(data) {
				return errors.New("TOML 字符串转义不完整")
			}
			if data[*index] == '\n' || data[*index] == '\r' {
				return errors.New("TOML 字符串转义不能跨行")
			}
			*index++
			continue
		}
		if character == '"' {
			*index++
			return nil
		}
		if character == '\n' || character == '\r' {
			return errors.New("TOML 字符串缺少结束引号")
		}
		*index++
	}
	return errors.New("TOML 字符串缺少结束引号")
}

func consumeTomlLiteralString(data []byte, index *int) error {
	*index++
	for *index < len(data) {
		character := data[*index]
		if character == '\'' {
			*index++
			return nil
		}
		if character == '\n' || character == '\r' {
			return errors.New("TOML 字符串缺少结束引号")
		}
		*index++
	}
	return errors.New("TOML 字符串缺少结束引号")
}

func consumeTomlMultilineString(data []byte, index *int) error {
	*index += 3
	for *index < len(data) {
		if data[*index] == '\\' {
			*index += 2
			continue
		}
		if *index+2 < len(data) && data[*index] == data[*index+1] && data[*index] == data[*index+2] {
			*index += 3
			return nil
		}
		*index++
	}
	return errors.New("TOML 多行字符串缺少结束引号")
}

func checkTomlConflicts(display string, userBase []byte, body string) ([]string, []string, error) {
	proposed, err := parseTomlDocument([]byte(body), "插件建议的 TOML 配置")
	if err != nil {
		return nil, nil, err
	}
	existing, err := parseTomlDocument(userBase, fmt.Sprintf("现有配置文件 %s", display))
	if err != nil {
		return nil, nil, err
	}
	var conflicts []string
	conflictedTables := make(map[string]bool)
	normalPaths := make([]string, 0, len(proposed.normalTables))
	for path := range proposed.normalTables {
		normalPaths = append(normalPaths, path)
	}
	sort.Strings(normalPaths)
	for _, path := range normalPaths {
		name := proposed.normalTables[path]
		if _, duplicate := existing.normalTables[path]; duplicate {
			conflicts = append(conflicts, fmt.Sprintf("TOML 表 [%s] 已存在于现有配置中", name))
			conflictedTables[path] = true
			continue
		}
		if _, clash := existing.arrayPaths[path]; clash {
			conflicts = append(conflicts, fmt.Sprintf("TOML 表 [%s] 与现有配置的数组表冲突", name))
			conflictedTables[path] = true
		}
	}
	arrayPaths := make([]string, 0, len(proposed.arrayPaths))
	for path := range proposed.arrayPaths {
		arrayPaths = append(arrayPaths, path)
	}
	sort.Strings(arrayPaths)
	for _, path := range arrayPaths {
		name := proposed.arrayPaths[path]
		if _, clash := existing.normalTables[path]; clash {
			conflicts = append(conflicts, fmt.Sprintf("TOML 数组表 [[%s]] 与现有配置的普通表冲突", name))
		}
	}
	for _, entry := range proposed.entries {
		if entry.array || conflictedTables[entry.tablePathKey] {
			continue
		}
		if _, duplicate := existing.normalKeyPaths[entry.fullPathKey]; duplicate {
			conflicts = append(conflicts, fmt.Sprintf("TOML 键 %s 已存在于现有配置中", entry.fullDisplay))
		}
	}
	defaultPaths := make(map[string]struct{})
	for path := range proposed.arrayDefaultTrue {
		defaultPaths[path] = struct{}{}
	}
	for path := range existing.arrayDefaultTrue {
		defaultPaths[path] = struct{}{}
	}
	sortedDefaultPaths := make([]string, 0, len(defaultPaths))
	for path := range defaultPaths {
		sortedDefaultPaths = append(sortedDefaultPaths, path)
	}
	sort.Strings(sortedDefaultPaths)
	for _, path := range sortedDefaultPaths {
		if proposed.arrayDefaultTrue[path]+existing.arrayDefaultTrue[path] <= 1 {
			continue
		}
		name := proposed.arrayPaths[path]
		if name == "" {
			name = existing.arrayPaths[path]
		}
		conflicts = append(conflicts, fmt.Sprintf("TOML 数组表 [[%s]] 存在重复的 default = true", name))
	}
	return conflicts, nil, nil
}
