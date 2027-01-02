package services

import (
	"context"
	"errors"
	"fmt"
	"time"
)

// NetworkRuntimeInspection is a side-effect-free view of the engine state. It
// only queries an already connected Core and never starts one just to read
// status.
type NetworkRuntimeInspection struct {
	Phase         string `json:"phase"`
	Connected     bool   `json:"connected"`
	Elevated      bool   `json:"elevated"`
	Transitioning bool   `json:"transitioning,omitempty"`
	Transition    string `json:"transition,omitempty"`
	ProxyRunning  bool   `json:"proxy_running"`
	Reason        string `json:"reason,omitempty"`
	Error         string `json:"error,omitempty"`
}

type networkEngineStatus struct {
	Engine engineState `json:"engine"`
	Proxy  *struct {
		Running bool `json:"running"`
	} `json:"proxy,omitempty"`
}

// TunInspectSnapshot mirrors the engine tun.inspect DTO for the desktop layer.
type TunInspectSnapshot struct {
	Supported            bool                `json:"supported"`
	Owned                bool                `json:"owned"`
	Adapters             []TunInspectAdapter `json:"adapters"`
	Devices              []TunInspectDevice  `json:"devices"`
	Routes               []TunInspectRoute   `json:"routes"`
	ActiveRouteCount     int                 `json:"active_route_count"`
	PersistentRouteCount int                 `json:"persistent_route_count"`
	HasDefaultRoute      bool                `json:"has_default_route"`
}

type TunInspectAdapter struct {
	Name           string `json:"name"`
	Description    string `json:"description"`
	InterfaceIndex int    `json:"interface_index"`
	PNPDeviceID    string `json:"pnp_device_id"`
	InterfaceGUID  string `json:"interface_guid"`
}

type TunInspectDevice struct {
	InstanceID   string `json:"instance_id"`
	FriendlyName string `json:"friendly_name"`
}

type TunInspectRoute struct {
	DestinationPrefix string `json:"destination_prefix"`
	AddressFamily     int    `json:"address_family"`
	InterfaceIndex    int    `json:"interface_index"`
	InterfaceAlias    string `json:"interface_alias"`
	NextHop           string `json:"next_hop"`
	PolicyStore       string `json:"policy_store"`
}

type tunRecoverResult struct {
	Recovered  bool               `json:"recovered"`
	Inspection TunInspectSnapshot `json:"inspection"`
}

func normalizeTunInspectSnapshot(snapshot TunInspectSnapshot) TunInspectSnapshot {
	if snapshot.Adapters == nil {
		snapshot.Adapters = []TunInspectAdapter{}
	}
	if snapshot.Devices == nil {
		snapshot.Devices = []TunInspectDevice{}
	}
	if snapshot.Routes == nil {
		snapshot.Routes = []TunInspectRoute{}
	}
	return snapshot
}

func (s *EngineService) InspectNetworkRuntime(ctx context.Context) NetworkRuntimeInspection {
	if s == nil {
		return NetworkRuntimeInspection{Phase: "stopped"}
	}
	if phase := s.currentTransition(); phase != "" {
		return NetworkRuntimeInspection{
			Phase:         "transitioning",
			Transitioning: true,
			Transition:    phase,
			Connected:     s.client != nil && s.client.Hello().ProtocolVersion != 0,
		}
	}
	if s.client == nil {
		return NetworkRuntimeInspection{Phase: "stopped"}
	}
	hello := s.client.Hello()
	if hello.ProtocolVersion == 0 {
		return NetworkRuntimeInspection{Phase: "stopped"}
	}
	if _, hasDeadline := ctx.Deadline(); !hasDeadline {
		var cancel context.CancelFunc
		ctx, cancel = context.WithTimeout(ctx, 3*time.Second)
		defer cancel()
	}
	var status networkEngineStatus
	if err := s.client.Request(ctx, "engine.status", nil, &status); err != nil {
		return NetworkRuntimeInspection{
			Phase:     "unknown",
			Connected: true,
			Elevated:  hello.Elevated,
			Error:     err.Error(),
		}
	}
	proxyRunning := status.Proxy != nil && status.Proxy.Running
	return NetworkRuntimeInspection{
		Phase:        status.Engine.State,
		Connected:    true,
		Elevated:     hello.Elevated,
		ProxyRunning: proxyRunning,
		Reason:       status.Engine.Reason,
	}
}

// InspectNetworkTun asks the engine for its strict LinkPilot TUN ownership
// inventory. It reuses the engine's single ownership implementation through the
// tun.inspect RPC instead of duplicating adapter or route matching in desktop.
func (s *EngineService) InspectNetworkTun(ctx context.Context) (TunInspectSnapshot, error) {
	if s == nil || s.client == nil {
		return TunInspectSnapshot{}, errors.New("聚合核心客户端不可用")
	}
	if _, err := s.client.Ensure(ctx); err != nil {
		return TunInspectSnapshot{}, fmt.Errorf("连接聚合核心失败：%w", err)
	}
	var snapshot TunInspectSnapshot
	if err := s.client.Request(ctx, "tun.inspect", nil, &snapshot); err != nil {
		return TunInspectSnapshot{}, fmt.Errorf("检查 TUN 状态失败：%w", err)
	}
	return normalizeTunInspectSnapshot(snapshot), nil
}

// RecoverNetworkTun removes stale LinkPilot TUN state via the elevated Core.
// The engine independently refuses while its runtime, TUN, or proxy is active.
func (s *EngineService) RecoverNetworkTun(ctx context.Context) (TunInspectSnapshot, error) {
	if s == nil || s.client == nil {
		return TunInspectSnapshot{}, errors.New("聚合核心客户端不可用")
	}
	if err := s.acquireLifecycle(ctx); err != nil {
		return TunInspectSnapshot{}, err
	}
	defer s.releaseLifecycle()
	s.mu.Lock()
	closing := s.closing
	s.mu.Unlock()
	if closing {
		return TunInspectSnapshot{}, errors.New("LinkPilot 正在退出")
	}
	if err := s.ensureNetworkServiceInactive("清理残留 TUN"); err != nil {
		return TunInspectSnapshot{}, err
	}
	hello, err := s.client.EnsureElevated(ctx)
	if err != nil {
		return TunInspectSnapshot{}, err
	}
	if !hello.Elevated {
		return TunInspectSnapshot{}, errors.New("独立聚合核心未获得管理员权限")
	}
	defer func() {
		shutdownCtx, cancel := context.WithTimeout(context.Background(), 5*time.Second)
		s.client.Shutdown(shutdownCtx)
		cancel()
	}()
	var result tunRecoverResult
	if err := s.client.Request(ctx, "tun.recover", nil, &result); err != nil {
		return TunInspectSnapshot{}, fmt.Errorf("清理残留 TUN 失败：%w", err)
	}
	inspection := normalizeTunInspectSnapshot(result.Inspection)
	if !result.Recovered || inspection.Owned {
		return inspection, errors.New("清理后仍检测到 LinkPilot 残留 TUN 状态")
	}
	return inspection, nil
}

// RestoreSystemProxyForNetworkRepair restores a stale LinkPilot-owned system
// proxy only while the engine and proxy are inactive. It reuses the existing
// restore journal, corrupt-marker recovery, and verification path.
func (s *EngineService) RestoreSystemProxyForNetworkRepair(ctx context.Context) error {
	if err := s.acquireLifecycle(ctx); err != nil {
		return err
	}
	defer s.releaseLifecycle()
	s.mu.Lock()
	closing := s.closing
	s.mu.Unlock()
	if closing {
		return errors.New("LinkPilot 正在退出")
	}
	if err := s.ensureNetworkServiceInactive("恢复系统代理"); err != nil {
		return err
	}
	// Informational messages (for example an already user-edited proxy or a
	// recovered corrupt marker) describe a safe no-op or completed cleanup, not
	// a failure; the refreshed diagnosis reports the resulting state.
	_, err := restoreSystemProxyDetailed()
	return err
}

func (s *EngineService) ensureNetworkServiceInactive(action string) error {
	if s == nil || s.client == nil {
		return nil
	}
	if phase := s.currentTransition(); phase != "" {
		return fmt.Errorf("网络服务正在切换状态（%s），无法%s", phase, action)
	}
	hello := s.client.Hello()
	if hello.ProtocolVersion == 0 {
		return nil
	}
	statusCtx, cancel := context.WithTimeout(context.Background(), 3*time.Second)
	defer cancel()
	var status networkEngineStatus
	if err := s.client.Request(statusCtx, "engine.status", nil, &status); err != nil {
		return fmt.Errorf("无法确认网络服务已停止：%w", err)
	}
	if status.Engine.State != "stopped" && status.Engine.State != "failed" {
		return fmt.Errorf("请先停止网络服务，再%s", action)
	}
	if status.Proxy != nil && status.Proxy.Running {
		return fmt.Errorf("请先停止代理服务，再%s", action)
	}
	return nil
}
