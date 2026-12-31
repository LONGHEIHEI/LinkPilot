package plugins

import (
	"fmt"
	"strconv"
	"strings"
)

// Version is a strict semantic version (major.minor.patch with optional
// prerelease and build metadata). Build metadata is ignored for precedence.
type Version struct {
	Major      int
	Minor      int
	Patch      int
	Prerelease []string
	Build      string
}

// ParseVersion accepts only full semver strings; shorthand such as "1.0" is
// rejected so persisted manifests and upgrades stay unambiguous.
func ParseVersion(input string) (Version, error) {
	value := strings.TrimSpace(input)
	if value == "" || len(value) > 64 {
		return Version{}, fmt.Errorf("版本号必须是非空的语义化版本（例如 1.0.0）")
	}
	if strings.HasPrefix(value, "v") || strings.HasPrefix(value, "V") {
		return Version{}, fmt.Errorf("版本号不能带 v 前缀：%s", input)
	}
	build := ""
	if index := strings.IndexByte(value, '+'); index >= 0 {
		build = value[index+1:]
		value = value[:index]
		if !validIdentifiers(build, false) {
			return Version{}, fmt.Errorf("版本号构建元数据无效：%s", input)
		}
	}
	pre := ""
	if index := strings.IndexByte(value, '-'); index >= 0 {
		pre = value[index+1:]
		value = value[:index]
		if !validIdentifiers(pre, true) {
			return Version{}, fmt.Errorf("版本号预发布标识无效：%s", input)
		}
	}
	parts := strings.Split(value, ".")
	if len(parts) != 3 {
		return Version{}, fmt.Errorf("版本号必须是 major.minor.patch 格式：%s", input)
	}
	numbers := [3]int{}
	for index, part := range parts {
		if part == "" || (len(part) > 1 && part[0] == '0') {
			return Version{}, fmt.Errorf("版本号段无效：%s", input)
		}
		for _, ch := range part {
			if ch < '0' || ch > '9' {
				return Version{}, fmt.Errorf("版本号段无效：%s", input)
			}
		}
		parsed, err := strconv.Atoi(part)
		if err != nil {
			return Version{}, fmt.Errorf("版本号段超出范围：%s", input)
		}
		numbers[index] = parsed
	}
	result := Version{Major: numbers[0], Minor: numbers[1], Patch: numbers[2], Build: build}
	if pre != "" {
		result.Prerelease = strings.Split(pre, ".")
	}
	return result, nil
}

func validIdentifiers(value string, rejectLeadingZero bool) bool {
	if value == "" {
		return false
	}
	for _, part := range strings.Split(value, ".") {
		if part == "" {
			return false
		}
		numeric := true
		for _, ch := range part {
			switch {
			case ch >= '0' && ch <= '9':
			case ch >= 'a' && ch <= 'z':
			case ch >= 'A' && ch <= 'Z':
			case ch == '-':
				numeric = false
			default:
				return false
			}
		}
		if rejectLeadingZero && numeric && len(part) > 1 && part[0] == '0' {
			return false
		}
	}
	return true
}

// String returns the canonical version string.
func (v Version) String() string {
	value := fmt.Sprintf("%d.%d.%d", v.Major, v.Minor, v.Patch)
	if len(v.Prerelease) > 0 {
		value += "-" + strings.Join(v.Prerelease, ".")
	}
	if v.Build != "" {
		value += "+" + v.Build
	}
	return value
}

// Compare returns -1, 0 or 1 following SemVer 2.0 precedence.
func (v Version) Compare(other Version) int {
	for _, pair := range [][2]int{{v.Major, other.Major}, {v.Minor, other.Minor}, {v.Patch, other.Patch}} {
		if pair[0] < pair[1] {
			return -1
		}
		if pair[0] > pair[1] {
			return 1
		}
	}
	if len(v.Prerelease) == 0 && len(other.Prerelease) == 0 {
		return 0
	}
	if len(v.Prerelease) == 0 {
		return 1
	}
	if len(other.Prerelease) == 0 {
		return -1
	}
	for index := 0; index < len(v.Prerelease) && index < len(other.Prerelease); index++ {
		left, right := v.Prerelease[index], other.Prerelease[index]
		if left == right {
			continue
		}
		leftNumber, leftErr := strconv.Atoi(left)
		rightNumber, rightErr := strconv.Atoi(right)
		switch {
		case leftErr == nil && rightErr == nil:
			if leftNumber < rightNumber {
				return -1
			}
			return 1
		case leftErr == nil:
			return -1
		case rightErr == nil:
			return 1
		default:
			if left < right {
				return -1
			}
			return 1
		}
	}
	if len(v.Prerelease) < len(other.Prerelease) {
		return -1
	}
	if len(v.Prerelease) > len(other.Prerelease) {
		return 1
	}
	return 0
}

type comparator struct {
	op      string
	version Version
}

// Constraint is a host API compatibility range such as ">=1.0.0 <2.0.0".
// Bare versions are treated as exact equality. Whitespace separates clauses;
// commas are also accepted.
type Constraint struct {
	raw     string
	clauses []comparator
}

// ParseConstraint validates and compiles a host API constraint.
func ParseConstraint(input string) (Constraint, error) {
	raw := strings.TrimSpace(input)
	if raw == "" || len(raw) > 128 {
		return Constraint{}, fmt.Errorf("host_api 兼容范围不能为空")
	}
	replaced := strings.ReplaceAll(raw, ",", " ")
	fields := strings.Fields(replaced)
	if len(fields) == 0 || len(fields) > 8 {
		return Constraint{}, fmt.Errorf("host_api 兼容范围格式无效：%s", input)
	}
	// Allow ">= 1.0.0" by joining a standalone operator with its version.
	tokens := make([]string, 0, len(fields))
	for index := 0; index < len(fields); index++ {
		field := fields[index]
		if isOperator(field) {
			if index+1 >= len(fields) {
				return Constraint{}, fmt.Errorf("host_api 兼容范围缺少版本号：%s", input)
			}
			index++
			field += fields[index]
		}
		tokens = append(tokens, field)
	}
	result := Constraint{raw: raw}
	for _, token := range tokens {
		op := "="
		versionText := token
		for _, candidate := range []string{">=", "<=", ">", "<", "="} {
			if strings.HasPrefix(token, candidate) {
				op = candidate
				versionText = token[len(candidate):]
				break
			}
		}
		if strings.HasPrefix(versionText, "==") {
			return Constraint{}, fmt.Errorf("host_api 兼容范围格式无效：%s", input)
		}
		version, err := ParseVersion(versionText)
		if err != nil {
			return Constraint{}, fmt.Errorf("host_api 兼容范围无效：%w", err)
		}
		result.clauses = append(result.clauses, comparator{op: op, version: version})
	}
	return result, nil
}

func isOperator(value string) bool {
	switch value {
	case ">=", "<=", ">", "<", "=":
		return true
	default:
		return false
	}
}

// String returns the original constraint text.
func (c Constraint) String() string {
	return c.raw
}

// Allows reports whether version satisfies every clause.
func (c Constraint) Allows(version Version) bool {
	if len(c.clauses) == 0 {
		return false
	}
	for _, clause := range c.clauses {
		order := version.Compare(clause.version)
		switch clause.op {
		case ">=":
			if order < 0 {
				return false
			}
		case ">":
			if order <= 0 {
				return false
			}
		case "<=":
			if order > 0 {
				return false
			}
		case "<":
			if order >= 0 {
				return false
			}
		case "=":
			if order != 0 {
				return false
			}
		}
	}
	return true
}
