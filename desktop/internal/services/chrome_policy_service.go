package services

import (
	"context"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/engineclient"
)

const (
	chromePolicyManageMethod   = "chrome_policy.manage"
	chromePolicyServiceTimeout = 15 * time.Second
)

var errChromePolicyServiceOutdated = errors.New("LinkPilot Core Service 版本过旧，不支持管理 Chrome 策略；请重新安装或升级 LinkPilot")

type chromePolicyServiceValue struct {
	Name     string `json:"name"`
	Data     string `json:"data"`
	IsString bool   `json:"is_string"`
}

// chromePolicyServiceRegistry routes Chrome policy reads/writes/deletes through
// the privileged Core Service. The desktop process runs at medium integrity and
// cannot reliably create values below an ACL-protected Policies key; the
// service authenticates the caller and derives the target HKU SID.
type chromePolicyServiceRegistry struct {
	reusable *engineclient.Client
	// invoke overrides the client transport for focused unit tests.
	invoke func(params map[string]any, target any) error
}

func newChromePolicyServiceRegistry(client *engineclient.Client) chromePolicyRegistry {
	return &chromePolicyServiceRegistry{reusable: client}
}

func (r *chromePolicyServiceRegistry) ListValues(root, path string) ([]chromePolicyRegistryValue, error) {
	scope, targetSID, err := chromePolicyServiceTarget(root, path)
	if err != nil {
		return nil, err
	}
	params := map[string]any{"operation": "list", "scope": scope}
	if targetSID != "" {
		params["target_sid"] = targetSID
	}
	var result struct {
		Values []chromePolicyServiceValue `json:"values"`
	}
	if err := r.call(params, &result); err != nil {
		return nil, err
	}
	values := make([]chromePolicyRegistryValue, 0, len(result.Values))
	for _, value := range result.Values {
		values = append(values, chromePolicyRegistryValue{
			Name: value.Name, Data: value.Data, IsString: value.IsString,
		})
	}
	return values, nil
}

func (r *chromePolicyServiceRegistry) SetString(root, path, name, value string) error {
	if strings.EqualFold(strings.TrimSpace(root), chromePolicyRootHKLM) {
		return errors.New("拒绝写入计算机级 Chrome 策略")
	}
	scope, targetSID, err := chromePolicyServiceTarget(root, path)
	if err != nil {
		return err
	}
	if scope != "user" {
		return errors.New("拒绝写入计算机级 Chrome 策略")
	}
	params := map[string]any{
		"operation": "set", "scope": scope, "name": name, "value": value,
	}
	if targetSID != "" {
		params["target_sid"] = targetSID
	}
	return r.call(params, nil)
}

func (r *chromePolicyServiceRegistry) DeleteValue(root, path, name string) error {
	if strings.EqualFold(strings.TrimSpace(root), chromePolicyRootHKLM) {
		return errors.New("拒绝删除计算机级 Chrome 策略")
	}
	scope, targetSID, err := chromePolicyServiceTarget(root, path)
	if err != nil {
		return err
	}
	if scope != "user" {
		return errors.New("拒绝删除计算机级 Chrome 策略")
	}
	params := map[string]any{"operation": "delete", "scope": scope, "name": name}
	if targetSID != "" {
		params["target_sid"] = targetSID
	}
	return r.call(params, nil)
}

func (r *chromePolicyServiceRegistry) UserHiveExists(sid string) bool {
	sid = strings.TrimSpace(sid)
	if sid == "" || strings.ContainsAny(sid, `\/`) {
		return false
	}
	params := map[string]any{"operation": "user_hive_exists", "scope": "user", "target_sid": sid}
	var result struct {
		Exists bool `json:"exists"`
	}
	if err := r.call(params, &result); err != nil {
		return false
	}
	return result.Exists
}

func chromePolicyServiceTarget(root, path string) (scope, targetSID string, err error) {
	normalizedRoot := strings.ToUpper(strings.TrimSpace(root))
	normalizedPath := strings.TrimSpace(path)
	lowerPath := strings.ToLower(normalizedPath)
	switch normalizedRoot {
	case chromePolicyRootHKCU:
		if lowerPath != strings.ToLower(chromePolicyRegistryPath) {
			return "", "", errors.New("拒绝访问非 Chrome 策略注册表路径")
		}
		return "user", "", nil
	case chromePolicyRootHKLM:
		switch lowerPath {
		case strings.ToLower(chromePolicyRegistryPath):
			return "machine", "", nil
		case strings.ToLower(chromePolicyRegistryPathWOW6432):
			return "machine_wow6432", "", nil
		default:
			return "", "", errors.New("拒绝访问非 Chrome 策略注册表路径")
		}
	case chromePolicyRootHKU:
		suffix := `\` + strings.ToLower(chromePolicyRegistryPath)
		if !strings.HasSuffix(lowerPath, suffix) {
			return "", "", errors.New("拒绝访问非 Chrome 策略注册表路径")
		}
		sid := strings.TrimSpace(normalizedPath[:len(normalizedPath)-len(suffix)])
		if sid == "" || strings.ContainsAny(sid, `\/`) {
			return "", "", errors.New("拒绝无效的 HKU 目标用户 SID")
		}
		return "user", sid, nil
	default:
		return "", "", errors.New("拒绝访问未知的 Chrome 策略注册表根")
	}
}

func (r *chromePolicyServiceRegistry) call(params map[string]any, target any) error {
	if r != nil && r.invoke != nil {
		return r.invoke(params, target)
	}
	ctx, cancel := context.WithTimeout(context.Background(), chromePolicyServiceTimeout)
	defer cancel()
	if r != nil && r.reusable != nil {
		hello := r.reusable.Hello()
		if hello.Launcher == "service" && hello.ProtocolVersion == engineclient.ProtocolVersion {
			if !slices.Contains(hello.Capabilities, chromePolicyManageMethod) {
				return errChromePolicyServiceOutdated
			}
			err := r.reusable.Request(ctx, chromePolicyManageMethod, params, target)
			if err == nil {
				return nil
			}
			var remote *engineclient.RemoteError
			if errors.As(err, &remote) {
				return err
			}
			// If the shared session dropped, fall through to a one-shot service
			// session; otherwise keep the transport/timeout error visible.
			if r.reusable.Hello().Launcher == "service" {
				return err
			}
		}
	}
	client := engineclient.NewServiceClient()
	defer client.Close()
	hello, err := client.Ensure(ctx)
	if err != nil {
		return fmt.Errorf("无法连接 LinkPilot Core Service：%w", err)
	}
	if !slices.Contains(hello.Capabilities, chromePolicyManageMethod) {
		return errChromePolicyServiceOutdated
	}
	return client.Request(ctx, chromePolicyManageMethod, params, target)
}
