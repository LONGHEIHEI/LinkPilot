package headless

import (
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"io"

	"github.com/LONGHEIHEI/LinkPilot/desktop/internal/services"
)

func decodeStrictParams(raw json.RawMessage, out any) *RPCError {
	trimmed := bytes.TrimSpace(raw)
	if len(trimmed) == 0 || bytes.Equal(trimmed, []byte("null")) {
		return nil
	}
	decoder := json.NewDecoder(bytes.NewReader(trimmed))
	decoder.DisallowUnknownFields()
	if err := decoder.Decode(out); err != nil {
		return rpcError(CodeInvalidParams, "invalid_params", "invalid params: "+err.Error(), nil)
	}
	if err := decoder.Decode(&struct{}{}); err != io.EOF {
		return rpcError(CodeInvalidParams, "invalid_params", "invalid params: unexpected trailing JSON", nil)
	}
	return nil
}

func (s *Server) handleNetworkDiagnose(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload struct {
		Scope string `json:"scope"`
	}
	if rpcErr := decodeStrictParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	scope := payload.Scope
	switch scope {
	case "":
		scope = services.NetworkScopeAll
	case services.NetworkScopeAll, services.NetworkScopeLocal, services.NetworkScopeConnectivity:
	default:
		return nil, rpcError(
			CodeInvalidParams,
			"invalid_params",
			"scope must be one of: all, local, connectivity",
			nil,
		), nil
	}
	if s.services == nil || s.services.Network == nil {
		return nil, rpcError(CodeServiceError, "service_error", "network diagnostics service is unavailable", nil), nil
	}
	diagnosis, err := awaitOp(ctx, func() (services.NetworkDiagnosis, error) {
		return s.services.Network.Diagnose(ctx, scope)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		return nil, s.serviceError(ctx, err, "network"), nil
	}
	return diagnosis, nil, nil
}

func (s *Server) handleNetworkRepair(ctx context.Context, params json.RawMessage) (any, *RPCError, func()) {
	var payload services.NetworkRepairParams
	if rpcErr := decodeStrictParams(params, &payload); rpcErr != nil {
		return nil, rpcErr, nil
	}
	if _, err := services.ValidateNetworkRepairParams(payload.Actions, payload.Confirm, payload.DryRun); err != nil {
		return nil, rpcError(CodeInvalidParams, "invalid_params", err.Error(), nil), nil
	}
	if s.services == nil || s.services.Network == nil {
		return nil, rpcError(CodeServiceError, "service_error", "network repair service is unavailable", nil), nil
	}
	result, err := awaitOp(ctx, func() (services.NetworkRepairResult, error) {
		return s.services.Network.Repair(ctx, payload)
	})
	if err != nil {
		if ctx.Err() != nil {
			return nil, contextRPCError(ctx), nil
		}
		if errors.Is(err, services.ErrNetworkRepairInvalidParams) {
			return nil, rpcError(CodeInvalidParams, "invalid_params", err.Error(), nil), nil
		}
		return nil, s.serviceError(ctx, err, "network"), nil
	}
	return result, nil, nil
}
