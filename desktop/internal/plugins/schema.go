package plugins

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"math"
	"reflect"
	"unicode/utf8"
)

const (
	maxSchemaDepth = 8
	maxSchemaNodes = 256
	maxSchemaProps = 64
	maxEnumValues  = 64
	maxStringLimit = 65536
	maxArrayLimit  = 1024
)

// ConfigSchema is the deliberately small JSON-Schema subset accepted in
// plugin.json. Unknown keywords are rejected, objects reject additional
// properties unless explicitly allowed, and defaults are validated up front.
type ConfigSchema struct {
	Type                 string                   `json:"type"`
	Title                string                   `json:"title,omitempty"`
	Description          string                   `json:"description,omitempty"`
	Properties           map[string]*ConfigSchema `json:"properties,omitempty"`
	Required             []string                 `json:"required,omitempty"`
	AdditionalProperties *bool                    `json:"additionalProperties,omitempty"`
	MinLength            *int                     `json:"minLength,omitempty"`
	MaxLength            *int                     `json:"maxLength,omitempty"`
	Enum                 []any                    `json:"enum,omitempty"`
	Default              json.RawMessage          `json:"default,omitempty"`
	Items                *ConfigSchema            `json:"items,omitempty"`
	MinItems             *int                     `json:"minItems,omitempty"`
	MaxItems             *int                     `json:"maxItems,omitempty"`
	Minimum              *float64                 `json:"minimum,omitempty"`
	Maximum              *float64                 `json:"maximum,omitempty"`
}

func validateSchema(schema *ConfigSchema) error {
	count := 0
	return walkSchema(schema, "$", 0, &count)
}

func walkSchema(schema *ConfigSchema, path string, depth int, count *int) error {
	if schema == nil {
		return fmt.Errorf("%s 不能为空", path)
	}
	*count++
	if *count > maxSchemaNodes {
		return fmt.Errorf("配置结构节点数量超过 %d", maxSchemaNodes)
	}
	if depth > maxSchemaDepth {
		return fmt.Errorf("%s 嵌套层级超过 %d", path, maxSchemaDepth)
	}
	if err := validateText("配置标题", schema.Title, false, 120); err != nil {
		return fmt.Errorf("%s: %w", path, err)
	}
	if err := validateText("配置描述", schema.Description, false, 300); err != nil {
		return fmt.Errorf("%s: %w", path, err)
	}
	if err := ensureConstraintsMatchType(schema, path); err != nil {
		return err
	}
	switch schema.Type {
	case "object":
		if len(schema.Properties) > maxSchemaProps {
			return fmt.Errorf("%s 的属性数量超过 %d", path, maxSchemaProps)
		}
		for name, child := range schema.Properties {
			if !configKeyPattern.MatchString(name) {
				return fmt.Errorf("%s 的属性名 %q 必须是小写蛇形命名（如 include_docker_hub）", path, name)
			}
			if err := walkSchema(child, path+"."+name, depth+1, count); err != nil {
				return err
			}
		}
		requiredSeen := map[string]struct{}{}
		for _, name := range schema.Required {
			if _, duplicate := requiredSeen[name]; duplicate {
				return fmt.Errorf("%s 的 required 包含重复字段 %q", path, name)
			}
			requiredSeen[name] = struct{}{}
			if _, exists := schema.Properties[name]; !exists {
				return fmt.Errorf("%s 的 required 引用了未声明字段 %q", path, name)
			}
		}
		if schema.AdditionalProperties == nil {
			deny := false
			schema.AdditionalProperties = &deny
		}
	case "string":
		if schema.MinLength != nil && *schema.MinLength < 0 {
			return fmt.Errorf("%s 的 minLength 不能为负", path)
		}
		if schema.MaxLength != nil && (*schema.MaxLength < 0 || *schema.MaxLength > maxStringLimit) {
			return fmt.Errorf("%s 的 maxLength 必须在 0-%d 之间", path, maxStringLimit)
		}
		if schema.MinLength != nil && schema.MaxLength != nil && *schema.MinLength > *schema.MaxLength {
			return fmt.Errorf("%s 的 minLength 不能大于 maxLength", path)
		}
	case "integer", "number":
		if schema.Minimum != nil && (math.IsNaN(*schema.Minimum) || math.IsInf(*schema.Minimum, 0)) {
			return fmt.Errorf("%s 的 minimum 无效", path)
		}
		if schema.Maximum != nil && (math.IsNaN(*schema.Maximum) || math.IsInf(*schema.Maximum, 0)) {
			return fmt.Errorf("%s 的 maximum 无效", path)
		}
		if schema.Minimum != nil && schema.Maximum != nil && *schema.Minimum > *schema.Maximum {
			return fmt.Errorf("%s 的 minimum 不能大于 maximum", path)
		}
	case "boolean":
	case "array":
		if schema.Items == nil {
			return fmt.Errorf("%s 的数组必须声明 items", path)
		}
		if err := walkSchema(schema.Items, path+"[]", depth+1, count); err != nil {
			return err
		}
		if schema.MinItems != nil && *schema.MinItems < 0 {
			return fmt.Errorf("%s 的 minItems 不能为负", path)
		}
		if schema.MaxItems != nil && (*schema.MaxItems < 0 || *schema.MaxItems > maxArrayLimit) {
			return fmt.Errorf("%s 的 maxItems 必须在 0-%d 之间", path, maxArrayLimit)
		}
		if schema.MinItems != nil && schema.MaxItems != nil && *schema.MinItems > *schema.MaxItems {
			return fmt.Errorf("%s 的 minItems 不能大于 maxItems", path)
		}
	default:
		return fmt.Errorf("%s 的类型无效：%q", path, schema.Type)
	}
	if len(schema.Enum) > maxEnumValues {
		return fmt.Errorf("%s 的 enum 不能超过 %d 项", path, maxEnumValues)
	}
	if len(schema.Enum) > 0 {
		if schema.Type == "object" || schema.Type == "array" {
			return fmt.Errorf("%s 的 %s 类型不支持 enum", path, schema.Type)
		}
		seen := make([]any, 0, len(schema.Enum))
		for _, item := range schema.Enum {
			if err := validateValue(schema, item, path+" (enum)"); err != nil {
				return err
			}
			for _, previous := range seen {
				if valuesEqual(previous, item) {
					return fmt.Errorf("%s 的 enum 包含重复值", path)
				}
			}
			seen = append(seen, item)
		}
	}
	if len(schema.Default) > 0 {
		var defaultValue any
		decoder := json.NewDecoder(bytes.NewReader(schema.Default))
		decoder.UseNumber()
		if err := decoder.Decode(&defaultValue); err != nil {
			return fmt.Errorf("%s 的默认值不是有效 JSON：%w", path, err)
		}
		if err := validateDefaultValue(schema, defaultValue, path+" (default)", 0); err != nil {
			return err
		}
	}
	return nil
}

func ensureConstraintsMatchType(schema *ConfigSchema, path string) error {
	if len(schema.Properties) > 0 || schema.Required != nil || schema.AdditionalProperties != nil {
		if schema.Type != "object" {
			return fmt.Errorf("%s 只有 object 类型可以声明 properties/required/additionalProperties", path)
		}
	}
	if schema.Items != nil || schema.MinItems != nil || schema.MaxItems != nil {
		if schema.Type != "array" {
			return fmt.Errorf("%s 只有 array 类型可以声明 items/minItems/maxItems", path)
		}
	}
	if schema.MinLength != nil || schema.MaxLength != nil {
		if schema.Type != "string" {
			return fmt.Errorf("%s 只有 string 类型可以声明 minLength/maxLength", path)
		}
	}
	if schema.Minimum != nil || schema.Maximum != nil {
		if schema.Type != "integer" && schema.Type != "number" {
			return fmt.Errorf("%s 只有 integer/number 类型可以声明 minimum/maximum", path)
		}
	}
	return nil
}

func validateDefaultValue(schema *ConfigSchema, value any, path string, depth int) error {
	if depth > maxSchemaDepth+1 {
		return fmt.Errorf("%s 默认值嵌套过深", path)
	}
	normalized, err := normalizeScalar(schema, value, path, 0)
	if err != nil {
		return err
	}
	applied, err := applyDefaultsValue(schema, normalized, path, 0)
	if err != nil {
		return err
	}
	return validateValue(schema, applied, path)
}

func cloneValue[T any](value T) T {
	data, err := json.Marshal(value)
	if err != nil {
		return value
	}
	var copy T
	if err := json.Unmarshal(data, &copy); err != nil {
		return value
	}
	return copy
}

// ApplyConfigDefaults validates input against schema, fills declared defaults
// and returns a normalized copy. Unknown properties and wrong types fail with
// a user-facing Chinese error naming the offending path.
func ApplyConfigDefaults(schema *ConfigSchema, input map[string]any) (map[string]any, error) {
	if schema == nil {
		schema = &ConfigSchema{Type: "object"}
	}
	if schema.Type != "object" {
		return nil, errors.New("插件配置结构无效：顶层必须是 object")
	}
	if input == nil {
		input = map[string]any{}
	}
	normalizedAny, err := normalizeForSchema(schema, input, "$")
	if err != nil {
		return nil, err
	}
	normalized, ok := normalizedAny.(map[string]any)
	if !ok {
		return nil, errors.New("插件配置必须是 JSON 对象")
	}
	result := map[string]any{}
	if err := applyObjectDefaults(schema, normalized, result, "$", 0); err != nil {
		return nil, err
	}
	if err := validateValue(schema, result, "$"); err != nil {
		return nil, err
	}
	return cloneValue(result), nil
}

func applyDefaultsValue(schema *ConfigSchema, input any, path string, depth int) (any, error) {
	if depth > maxSchemaDepth+1 {
		return nil, fmt.Errorf("%s 配置嵌套过深", path)
	}
	switch schema.Type {
	case "object":
		object, ok := input.(map[string]any)
		if !ok {
			return nil, fmt.Errorf("%s 必须是对象", path)
		}
		result := map[string]any{}
		if err := applyObjectDefaults(schema, object, result, path, depth); err != nil {
			return nil, err
		}
		return result, nil
	case "array":
		items, ok := input.([]any)
		if !ok {
			return nil, fmt.Errorf("%s 必须是数组", path)
		}
		result := make([]any, len(items))
		for index, item := range items {
			applied, err := applyDefaultsValue(schema.Items, item, fmt.Sprintf("%s[%d]", path, index), depth+1)
			if err != nil {
				return nil, err
			}
			result[index] = applied
		}
		return result, nil
	default:
		return input, nil
	}
}

func applyObjectDefaults(schema *ConfigSchema, input map[string]any, result map[string]any, path string, depth int) error {
	if len(input) > maxSchemaProps {
		return fmt.Errorf("%s 的配置项数量超过 %d", path, maxSchemaProps)
	}
	for key, value := range input {
		child, exists := schema.Properties[key]
		if !exists {
			if schema.AdditionalProperties != nil && *schema.AdditionalProperties {
				result[key] = cloneValue(value)
				continue
			}
			return fmt.Errorf("%s 包含未知配置项 %q", path, key)
		}
		converted, err := normalizeScalar(child, value, joinPath(path, key), depth+1)
		if err != nil {
			return err
		}
		applied, err := applyDefaultsValue(child, converted, joinPath(path, key), depth+1)
		if err != nil {
			return err
		}
		result[key] = applied
	}
	for key, child := range schema.Properties {
		if _, exists := result[key]; exists {
			continue
		}
		if len(child.Default) > 0 {
			var defaultValue any
			decoder := json.NewDecoder(bytes.NewReader(child.Default))
			decoder.UseNumber()
			if err := decoder.Decode(&defaultValue); err != nil {
				return fmt.Errorf("%s 的默认值无效：%w", joinPath(path, key), err)
			}
			normalized, err := normalizeForSchema(child, defaultValue, joinPath(path, key))
			if err != nil {
				return err
			}
			applied, err := applyDefaultsValue(child, normalized, joinPath(path, key), depth+1)
			if err != nil {
				return err
			}
			result[key] = applied
			continue
		}
		if schema.Required != nil && containsString(schema.Required, key) {
			return fmt.Errorf("%s 缺少必填配置项 %q", path, key)
		}
	}
	return nil
}

func normalizeForSchema(schema *ConfigSchema, value any, path string) (any, error) {
	return normalizeScalar(schema, value, path, 0)
}

func normalizeScalar(schema *ConfigSchema, value any, path string, depth int) (any, error) {
	if depth > maxSchemaDepth+2 {
		return nil, fmt.Errorf("%s 配置嵌套过深", path)
	}
	switch schema.Type {
	case "object":
		switch typed := value.(type) {
		case map[string]any:
			result := map[string]any{}
			for key, child := range typed {
				childSchema, ok := schema.Properties[key]
				if !ok {
					if schema.AdditionalProperties != nil && *schema.AdditionalProperties {
						result[key] = cloneValue(child)
						continue
					}
					return nil, fmt.Errorf("%s 包含未知配置项 %q", path, key)
				}
				converted, err := normalizeScalar(childSchema, child, joinPath(path, key), depth+1)
				if err != nil {
					return nil, err
				}
				result[key] = converted
			}
			return result, nil
		default:
			return nil, fmt.Errorf("%s 必须是对象", path)
		}
	case "array":
		var items []any
		switch typed := value.(type) {
		case []any:
			items = typed
		case []string:
			items = make([]any, len(typed))
			for index, item := range typed {
				items[index] = item
			}
		default:
			return nil, fmt.Errorf("%s 必须是数组", path)
		}
		result := make([]any, 0, len(items))
		for index, item := range items {
			converted, err := normalizeScalar(schema.Items, item, fmt.Sprintf("%s[%d]", path, index), depth+1)
			if err != nil {
				return nil, err
			}
			result = append(result, converted)
		}
		return result, nil
	case "string":
		text, ok := value.(string)
		if !ok {
			return nil, fmt.Errorf("%s 必须是字符串", path)
		}
		return text, nil
	case "boolean":
		boolean, ok := value.(bool)
		if !ok {
			return nil, fmt.Errorf("%s 必须是布尔值", path)
		}
		return boolean, nil
	case "integer", "number":
		number, ok := numberValue(value)
		if !ok {
			if schema.Type == "integer" {
				return nil, fmt.Errorf("%s 必须是整数", path)
			}
			return nil, fmt.Errorf("%s 必须是数字", path)
		}
		if schema.Type == "integer" && math.Trunc(number) != number {
			return nil, fmt.Errorf("%s 必须是整数", path)
		}
		return number, nil
	default:
		return nil, fmt.Errorf("%s 的配置类型无效", path)
	}
}

func numberValue(value any) (float64, bool) {
	switch typed := value.(type) {
	case float64:
		if math.IsNaN(typed) || math.IsInf(typed, 0) {
			return 0, false
		}
		return typed, true
	case float32:
		converted := float64(typed)
		if math.IsNaN(converted) || math.IsInf(converted, 0) {
			return 0, false
		}
		return converted, true
	case int:
		return float64(typed), true
	case int8:
		return float64(typed), true
	case int16:
		return float64(typed), true
	case int32:
		return float64(typed), true
	case int64:
		return float64(typed), true
	case uint:
		return float64(typed), true
	case uint8:
		return float64(typed), true
	case uint16:
		return float64(typed), true
	case uint32:
		return float64(typed), true
	case uint64:
		return float64(typed), true
	case json.Number:
		parsed, err := typed.Float64()
		if err != nil || math.IsNaN(parsed) || math.IsInf(parsed, 0) {
			return 0, false
		}
		return parsed, true
	default:
		return 0, false
	}
}

func validateValue(schema *ConfigSchema, value any, path string) error {
	switch schema.Type {
	case "object":
		object, ok := value.(map[string]any)
		if !ok {
			return fmt.Errorf("%s 必须是对象", path)
		}
		for key, child := range object {
			childSchema, exists := schema.Properties[key]
			if !exists {
				if schema.AdditionalProperties != nil && *schema.AdditionalProperties {
					continue
				}
				return fmt.Errorf("%s 包含未知配置项 %q", path, key)
			}
			if err := validateValue(childSchema, child, joinPath(path, key)); err != nil {
				return err
			}
		}
		for _, required := range schema.Required {
			if _, exists := object[required]; !exists {
				return fmt.Errorf("%s 缺少必填配置项 %q", path, required)
			}
		}
	case "string":
		text, ok := value.(string)
		if !ok {
			return fmt.Errorf("%s 必须是字符串", path)
		}
		if !utf8.ValidString(text) {
			return fmt.Errorf("%s 必须是有效的 UTF-8 文本", path)
		}
		length := utf8.RuneCountInString(text)
		if schema.MinLength != nil && length < *schema.MinLength {
			return fmt.Errorf("%s 长度不能少于 %d 个字符", path, *schema.MinLength)
		}
		if schema.MaxLength != nil && length > *schema.MaxLength {
			return fmt.Errorf("%s 长度不能超过 %d 个字符", path, *schema.MaxLength)
		}
		if err := validateEnum(schema, text, path); err != nil {
			return err
		}
	case "boolean":
		boolean, ok := value.(bool)
		if !ok {
			return fmt.Errorf("%s 必须是布尔值", path)
		}
		if err := validateEnum(schema, boolean, path); err != nil {
			return err
		}
	case "integer", "number":
		number, ok := numberValue(value)
		if !ok {
			if schema.Type == "integer" {
				return fmt.Errorf("%s 必须是整数", path)
			}
			return fmt.Errorf("%s 必须是数字", path)
		}
		if schema.Type == "integer" && math.Trunc(number) != number {
			return fmt.Errorf("%s 必须是整数", path)
		}
		if schema.Minimum != nil && number < *schema.Minimum {
			return fmt.Errorf("%s 不能小于 %v", path, *schema.Minimum)
		}
		if schema.Maximum != nil && number > *schema.Maximum {
			return fmt.Errorf("%s 不能大于 %v", path, *schema.Maximum)
		}
		if err := validateEnum(schema, number, path); err != nil {
			return err
		}
	case "array":
		items, ok := value.([]any)
		if !ok {
			return fmt.Errorf("%s 必须是数组", path)
		}
		if schema.MinItems != nil && len(items) < *schema.MinItems {
			return fmt.Errorf("%s 至少需要 %d 项", path, *schema.MinItems)
		}
		if schema.MaxItems != nil && len(items) > *schema.MaxItems {
			return fmt.Errorf("%s 最多允许 %d 项", path, *schema.MaxItems)
		}
		for index, item := range items {
			if err := validateValue(schema.Items, item, fmt.Sprintf("%s[%d]", path, index)); err != nil {
				return err
			}
		}
	default:
		return fmt.Errorf("%s 的配置类型无效", path)
	}
	return nil
}

func validateEnum(schema *ConfigSchema, value any, path string) error {
	if len(schema.Enum) == 0 {
		return nil
	}
	normalized := normalizeEnumValue(value)
	for _, allowed := range schema.Enum {
		if valuesEqual(normalizeEnumValue(allowed), normalized) {
			return nil
		}
	}
	return fmt.Errorf("%s 的取值不在允许范围内", path)
}

func normalizeEnumValue(value any) any {
	if number, ok := numberValue(value); ok {
		return number
	}
	return normalizeValue(value)
}

func normalizeValue(value any) any {
	switch typed := value.(type) {
	case json.Number:
		if number, ok := numberValue(typed); ok {
			return number
		}
		return typed.String()
	case []any:
		result := make([]any, len(typed))
		for index, item := range typed {
			result[index] = normalizeValue(item)
		}
		return result
	case map[string]any:
		result := make(map[string]any, len(typed))
		for key, item := range typed {
			result[key] = normalizeValue(item)
		}
		return result
	default:
		return value
	}
}

func valuesEqual(left, right any) bool {
	leftNumber, leftOK := numberValue(left)
	rightNumber, rightOK := numberValue(right)
	if leftOK || rightOK {
		return leftOK && rightOK && leftNumber == rightNumber
	}
	return reflect.DeepEqual(left, right)
}

func joinPath(base, key string) string {
	if base == "" || base == "$" {
		return "$." + key
	}
	return base + "." + key
}

func containsString(items []string, target string) bool {
	for _, item := range items {
		if item == target {
			return true
		}
	}
	return false
}
