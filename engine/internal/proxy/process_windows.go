//go:build windows

package proxy

import (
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

type tcpRowOwnerPID4 struct {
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

type udpRowOwnerPID4 struct {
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

func defaultProcessTableSource() processTableSource {
	return processTableSource{
		tcp4: func() []tcpOwnerEndpoint {
			rows := readOwnerTable[tcpRowOwnerPID4](
				getExtendedTCPTable, uintptr(windows.AF_INET), tcpTableOwnerPIDAll,
			)
			result := make([]tcpOwnerEndpoint, 0, len(rows))
			for _, row := range rows {
				result = append(result, tcpOwnerEndpoint{
					LocalPort: networkPort(row.LocalPort), RemotePort: networkPort(row.RemotePort),
					PID: row.OwningPID,
				})
			}
			return result
		},
		tcp6: func() []tcpOwnerEndpoint {
			rows := readOwnerTable[tcpRowOwnerPID6](
				getExtendedTCPTable, uintptr(windows.AF_INET6), tcpTableOwnerPIDAll,
			)
			result := make([]tcpOwnerEndpoint, 0, len(rows))
			for _, row := range rows {
				result = append(result, tcpOwnerEndpoint{
					LocalPort: networkPort(row.LocalPort), RemotePort: networkPort(row.RemotePort),
					PID: row.OwningPID,
				})
			}
			return result
		},
		udp4: func() []udpOwnerEndpoint {
			rows := readOwnerTable[udpRowOwnerPID4](
				getExtendedUDPTable, uintptr(windows.AF_INET), udpTableOwnerPID,
			)
			result := make([]udpOwnerEndpoint, 0, len(rows))
			for _, row := range rows {
				result = append(result, udpOwnerEndpoint{
					LocalPort: networkPort(row.LocalPort), PID: row.OwningPID,
				})
			}
			return result
		},
		udp6: func() []udpOwnerEndpoint {
			rows := readOwnerTable[udpRowOwnerPID6](
				getExtendedUDPTable, uintptr(windows.AF_INET6), udpTableOwnerPID,
			)
			result := make([]udpOwnerEndpoint, 0, len(rows))
			for _, row := range rows {
				result = append(result, udpOwnerEndpoint{
					LocalPort: networkPort(row.LocalPort), PID: row.OwningPID,
				})
			}
			return result
		},
		imageName: processImageBaseName,
	}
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

func processImageBaseName(pid uint32) string {
	if pid == 0 {
		return ""
	}
	path := queryProcessImageName(pid)
	if path == "" {
		path = toolhelpProcessName(pid)
	}
	if index := strings.LastIndexAny(path, `\/`); index >= 0 {
		path = path[index+1:]
	}
	return strings.TrimSpace(path)
}

func queryProcessImageName(pid uint32) string {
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

func toolhelpProcessName(pid uint32) string {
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
