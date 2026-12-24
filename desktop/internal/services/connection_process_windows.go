//go:build windows

package services

import (
	"net"
	"strconv"
	"strings"
	"unsafe"

	"golang.org/x/sys/windows"
)

const (
	tcpTableOwnerPIDAll = 5
	udpTableOwnerPID    = 1
)

var (
	getExtendedTCPTable = windows.NewLazySystemDLL("iphlpapi.dll").NewProc("GetExtendedTcpTable")
	getExtendedUDPTable = windows.NewLazySystemDLL("iphlpapi.dll").NewProc("GetExtendedUdpTable")
)

type tcpRowOwnerPID struct {
	State      uint32
	LocalAddr  uint32
	LocalPort  uint32
	RemoteAddr uint32
	RemotePort uint32
	OwningPID  uint32
}

type tcpRowOwnerPID6 struct {
	LocalAddr     [16]byte
	LocalScopeID  uint32
	LocalPort     uint32
	RemoteAddr    [16]byte
	RemoteScopeID uint32
	RemotePort    uint32
	State         uint32
	OwningPID     uint32
}

type udpRowOwnerPID struct {
	LocalAddr uint32
	LocalPort uint32
	OwningPID uint32
}

type udpRowOwnerPID6 struct {
	LocalAddr    [16]byte
	LocalScopeID uint32
	LocalPort    uint32
	OwningPID    uint32
}

type tcpEndpointPair struct {
	local  uint16
	remote uint16
}

func resolveConnectionProcesses(connections []connectionTelemetry) map[uint64]string {
	wantedTCP := make(map[tcpEndpointPair][]uint64, len(connections))
	wantedUDP := make(map[uint16][]uint64, len(connections))
	for _, item := range connections {
		if strings.TrimSpace(item.Process) != "" {
			continue
		}
		clientPort, ok := connectionEndpointPort(item.Client)
		if !ok {
			continue
		}
		if strings.Contains(strings.ToLower(item.Protocol), "udp") {
			wantedUDP[clientPort] = append(wantedUDP[clientPort], item.ID)
			continue
		}
		listenerPort, ok := connectionEndpointPort(item.Listener)
		if !ok {
			continue
		}
		key := tcpEndpointPair{local: clientPort, remote: listenerPort}
		wantedTCP[key] = append(wantedTCP[key], item.ID)
	}
	if len(wantedTCP) == 0 && len(wantedUDP) == 0 {
		return map[uint64]string{}
	}

	result := make(map[uint64]string)
	processCache := make(map[uint32]string)
	resolveName := func(pid uint32) string {
		name, exists := processCache[pid]
		if !exists {
			name = connectionProcessImageName(pid)
			processCache[pid] = name
		}
		return name
	}
	assign := func(ids []uint64, pid uint32) {
		if len(ids) == 0 {
			return
		}
		name := resolveName(pid)
		for _, id := range ids {
			result[id] = name
		}
	}
	if len(wantedTCP) > 0 {
		for _, row := range tcpOwnerRows() {
			key := tcpEndpointPair{
				local:  networkPort(row.LocalPort),
				remote: networkPort(row.RemotePort),
			}
			assign(wantedTCP[key], row.OwningPID)
		}
		for _, row := range tcpOwnerRows6() {
			key := tcpEndpointPair{
				local:  networkPort(row.LocalPort),
				remote: networkPort(row.RemotePort),
			}
			assign(wantedTCP[key], row.OwningPID)
		}
	}
	if len(wantedUDP) > 0 {
		for _, row := range udpOwnerRows() {
			assign(wantedUDP[networkPort(row.LocalPort)], row.OwningPID)
		}
		for _, row := range udpOwnerRows6() {
			assign(wantedUDP[networkPort(row.LocalPort)], row.OwningPID)
		}
	}
	return result
}

func connectionEndpointPort(address string) (uint16, bool) {
	_, portText, err := net.SplitHostPort(strings.TrimSpace(address))
	if err != nil {
		return 0, false
	}
	value, err := strconv.ParseUint(portText, 10, 16)
	if err != nil || value == 0 {
		return 0, false
	}
	return uint16(value), true
}

func tcpOwnerRows() []tcpRowOwnerPID {
	return readOwnerTable[tcpRowOwnerPID](
		getExtendedTCPTable, uintptr(windows.AF_INET), tcpTableOwnerPIDAll,
	)
}

func tcpOwnerRows6() []tcpRowOwnerPID6 {
	return readOwnerTable[tcpRowOwnerPID6](
		getExtendedTCPTable, uintptr(windows.AF_INET6), tcpTableOwnerPIDAll,
	)
}

func udpOwnerRows() []udpRowOwnerPID {
	return readOwnerTable[udpRowOwnerPID](
		getExtendedUDPTable, uintptr(windows.AF_INET), udpTableOwnerPID,
	)
}

func udpOwnerRows6() []udpRowOwnerPID6 {
	return readOwnerTable[udpRowOwnerPID6](
		getExtendedUDPTable, uintptr(windows.AF_INET6), udpTableOwnerPID,
	)
}

func readOwnerTable[T any](proc *windows.LazyProc, family uintptr, tableClass uintptr) []T {
	size := uint32(0)
	status, _, _ := proc.Call(
		0, uintptr(unsafe.Pointer(&size)), 0, family, tableClass, 0,
	)
	if status != uintptr(windows.ERROR_INSUFFICIENT_BUFFER) || size < 4 {
		return nil
	}
	buffer := make([]byte, size)
	status, _, _ = proc.Call(
		uintptr(unsafe.Pointer(&buffer[0])), uintptr(unsafe.Pointer(&size)), 0,
		family, tableClass, 0,
	)
	if status != 0 {
		return nil
	}
	count := *(*uint32)(unsafe.Pointer(&buffer[0]))
	var zero T
	rowSize := unsafe.Sizeof(zero)
	if rowSize == 0 {
		return nil
	}
	available := uint64(len(buffer) - 4)
	if uint64(count) > available/uint64(rowSize) {
		return nil
	}
	rows := make([]T, int(count))
	for index := range rows {
		offset := 4 + index*int(rowSize)
		rows[index] = *(*T)(unsafe.Pointer(&buffer[offset]))
	}
	return rows
}

func networkPort(value uint32) uint16 {
	port := uint16(value)
	return port<<8 | port>>8
}

func processImageName(pid uint32) string {
	handle, err := windows.OpenProcess(windows.PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
	if err != nil {
		return ""
	}
	defer windows.CloseHandle(handle)
	buffer := make([]uint16, 32768)
	size := uint32(len(buffer))
	if err := windows.QueryFullProcessImageName(handle, 0, &buffer[0], &size); err != nil {
		return ""
	}
	return windows.UTF16ToString(buffer[:size])
}

// connectionProcessImageName falls back to the Toolhelp process snapshot when
// OpenProcess cannot open a system/protected process for image-name queries.
func connectionProcessImageName(pid uint32) string {
	if name := processImageName(pid); name != "" {
		return name
	}
	return toolhelpProcessImageName(pid)
}

func toolhelpProcessImageName(pid uint32) string {
	snapshot, err := windows.CreateToolhelp32Snapshot(windows.TH32CS_SNAPPROCESS, 0)
	if err != nil {
		return ""
	}
	defer windows.CloseHandle(snapshot)
	entry := windows.ProcessEntry32{Size: uint32(unsafe.Sizeof(windows.ProcessEntry32{}))}
	if err := windows.Process32First(snapshot, &entry); err != nil {
		return ""
	}
	for {
		if entry.ProcessID == pid {
			return windows.UTF16ToString(entry.ExeFile[:])
		}
		if err := windows.Process32Next(snapshot, &entry); err != nil {
			return ""
		}
	}
}
