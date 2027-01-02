package plugins

import (
	"fmt"
	"strconv"
	"strings"
	"time"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/envcompat"
)

const (
	// DefaultIdleTimeout is the idle period after which an enabled plugin
	// process is stopped gracefully and restarted lazily on the next hook call.
	DefaultIdleTimeout = 120 * time.Second
	// DefaultMemoryLimitMB bounds committed memory for one plugin process tree
	// on platforms that support memory limits (Windows Job Objects).
	DefaultMemoryLimitMB = 256
	// DefaultMaxRestartsPerWindow is the crash-restart budget within
	// DefaultRestartWindow.
	DefaultMaxRestartsPerWindow = 3
	// DefaultRestartWindow is the rolling window for crash-restart history.
	DefaultRestartWindow = 60 * time.Second
	// MinMemoryLimitMB and MaxMemoryLimitMB bound the configured memory limit.
	MinMemoryLimitMB = 16
	MaxMemoryLimitMB = 4096
	// MaxIdleTimeout bounds the idle timeout (0 disables idle auto-stop).
	MaxIdleTimeout = 24 * time.Hour
	// MaxRestartWindow bounds the rolling restart window.
	MaxRestartWindow = 24 * time.Hour
	// MaxRestartsPerWindowLimit bounds the configurable crash-restart budget.
	MaxRestartsPerWindowLimit = 100
	// defaultMaxPluginProcesses is the Windows Job Object active-process limit
	// for one plugin tree (the plugin itself plus any helper child processes).
	defaultMaxPluginProcesses = 8
)

type runtimePolicy struct {
	idleTimeout          time.Duration
	memoryLimitBytes     uint64
	maxRestartsPerWindow int
	restartWindow        time.Duration
	maxProcesses         uint32
}

func defaultRuntimePolicy() runtimePolicy {
	return runtimePolicy{
		idleTimeout:          DefaultIdleTimeout,
		memoryLimitBytes:     uint64(DefaultMemoryLimitMB) << 20,
		maxRestartsPerWindow: DefaultMaxRestartsPerWindow,
		restartWindow:        DefaultRestartWindow,
		maxProcesses:         defaultMaxPluginProcesses,
	}
}

// resolveRuntimePolicy applies Options overrides, then LINKPILOT_PLUGIN_*
// environment overrides, then built-in defaults. Explicit options win over the
// environment; invalid values are rejected deterministically.
func resolveRuntimePolicy(options Options) (runtimePolicy, error) {
	policy := defaultRuntimePolicy()

	if options.IdleTimeout != nil {
		timeout := *options.IdleTimeout
		if timeout < 0 || timeout > MaxIdleTimeout {
			return policy, fmt.Errorf("插件空闲停止超时无效：必须在 0 到 %s 之间（0 表示禁用）", MaxIdleTimeout)
		}
		policy.idleTimeout = timeout
	} else if raw, ok := envcompat.Lookup("PLUGIN_IDLE_TIMEOUT_SECONDS"); ok {
		seconds, err := parseBoundedEnvInt("LINKPILOT_PLUGIN_IDLE_TIMEOUT_SECONDS", raw, 0, int(MaxIdleTimeout/time.Second))
		if err != nil {
			return policy, err
		}
		policy.idleTimeout = time.Duration(seconds) * time.Second
	}

	if options.MemoryLimitMB != 0 {
		if options.MemoryLimitMB < MinMemoryLimitMB || options.MemoryLimitMB > MaxMemoryLimitMB {
			return policy, fmt.Errorf("插件内存限制无效：必须在 %d 到 %d MiB 之间", MinMemoryLimitMB, MaxMemoryLimitMB)
		}
		policy.memoryLimitBytes = uint64(options.MemoryLimitMB) << 20
	} else if raw, ok := envcompat.Lookup("PLUGIN_MEMORY_LIMIT_MB"); ok {
		limit, err := parseBoundedEnvInt("LINKPILOT_PLUGIN_MEMORY_LIMIT_MB", raw, MinMemoryLimitMB, MaxMemoryLimitMB)
		if err != nil {
			return policy, err
		}
		policy.memoryLimitBytes = uint64(limit) << 20
	}

	if options.MaxRestartsPerWindow != 0 {
		if options.MaxRestartsPerWindow < 1 || options.MaxRestartsPerWindow > MaxRestartsPerWindowLimit {
			return policy, fmt.Errorf("插件重启次数上限无效：必须在 1 到 %d 之间", MaxRestartsPerWindowLimit)
		}
		policy.maxRestartsPerWindow = options.MaxRestartsPerWindow
	} else if raw, ok := envcompat.Lookup("PLUGIN_MAX_RESTARTS"); ok {
		limit, err := parseBoundedEnvInt("LINKPILOT_PLUGIN_MAX_RESTARTS", raw, 1, MaxRestartsPerWindowLimit)
		if err != nil {
			return policy, err
		}
		policy.maxRestartsPerWindow = limit
	}

	if options.RestartWindow != 0 {
		if options.RestartWindow < 0 || options.RestartWindow > MaxRestartWindow {
			return policy, fmt.Errorf("插件重启统计窗口无效：必须在 0 到 %s 之间（0 表示使用默认值）", MaxRestartWindow)
		}
		policy.restartWindow = options.RestartWindow
	} else if raw, ok := envcompat.Lookup("PLUGIN_RESTART_WINDOW_SECONDS"); ok {
		seconds, err := parseBoundedEnvInt("LINKPILOT_PLUGIN_RESTART_WINDOW_SECONDS", raw, 1, int(MaxRestartWindow/time.Second))
		if err != nil {
			return policy, err
		}
		policy.restartWindow = time.Duration(seconds) * time.Second
	}

	return policy, nil
}

func parseBoundedEnvInt(name, raw string, minimum, maximum int) (int, error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return 0, fmt.Errorf("环境变量 %s 不能为空", name)
	}
	value, err := strconv.Atoi(trimmed)
	if err != nil {
		return 0, fmt.Errorf("环境变量 %s 不是整数：%q", name, raw)
	}
	if value < minimum || value > maximum {
		return 0, fmt.Errorf("环境变量 %s 超出范围：必须在 %d 到 %d 之间", name, minimum, maximum)
	}
	return value, nil
}
