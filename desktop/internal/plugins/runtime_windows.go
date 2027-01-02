//go:build windows

package plugins

import (
	"fmt"
	"os/exec"
	"sync"
	"syscall"
	"unsafe"

	"golang.org/x/sys/windows"
)

var (
	ntdllModule         = windows.NewLazySystemDLL("ntdll.dll")
	procNtResumeProcess = ntdllModule.NewProc("NtResumeProcess")
)

// windowsProcessTree contains one plugin process tree in a Windows Job Object.
// The job enforces a kill-on-close lifecycle, a committed-memory cap for both
// the whole job and each process, and an active-process limit; creating the
// process suspended until it is assigned closes the child-spawn race.
type windowsProcessTree struct {
	mu     sync.Mutex
	job    windows.Handle
	closed bool
}

func newProcessTree(policy runtimePolicy) (processTree, error) {
	job, err := windows.CreateJobObject(nil, nil)
	if err != nil {
		return nil, fmt.Errorf("创建 Job Object 失败：%w", err)
	}
	var info windows.JOBOBJECT_EXTENDED_LIMIT_INFORMATION
	info.BasicLimitInformation.LimitFlags = windows.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE |
		windows.JOB_OBJECT_LIMIT_JOB_MEMORY |
		windows.JOB_OBJECT_LIMIT_PROCESS_MEMORY |
		windows.JOB_OBJECT_LIMIT_ACTIVE_PROCESS
	info.BasicLimitInformation.ActiveProcessLimit = policy.maxProcesses
	info.ProcessMemoryLimit = uintptr(policy.memoryLimitBytes)
	info.JobMemoryLimit = uintptr(policy.memoryLimitBytes)
	if _, err := windows.SetInformationJobObject(
		job,
		windows.JobObjectExtendedLimitInformation,
		uintptr(unsafe.Pointer(&info)),
		uint32(unsafe.Sizeof(info)),
	); err != nil {
		_ = windows.CloseHandle(job)
		return nil, fmt.Errorf("设置 Job Object 限制失败：%w", err)
	}
	return &windowsProcessTree{job: job}, nil
}

func (t *windowsProcessTree) configure(cmd *exec.Cmd) {
	if cmd.SysProcAttr == nil {
		cmd.SysProcAttr = &syscall.SysProcAttr{}
	}
	// Plugins are background helpers; never flash a console window. The
	// process must stay suspended until AssignProcessToJobObject succeeds.
	cmd.SysProcAttr.HideWindow = true
	cmd.SysProcAttr.CreationFlags |= windows.CREATE_SUSPENDED
}

func (t *windowsProcessTree) attach(cmd *exec.Cmd) error {
	if cmd.Process == nil {
		return fmt.Errorf("插件进程句柄不可用")
	}
	handle, err := windows.OpenProcess(
		windows.PROCESS_SET_QUOTA|windows.PROCESS_TERMINATE|windows.PROCESS_SUSPEND_RESUME|windows.PROCESS_QUERY_LIMITED_INFORMATION,
		false,
		uint32(cmd.Process.Pid),
	)
	if err != nil {
		return fmt.Errorf("打开插件进程失败：%w", err)
	}
	defer windows.CloseHandle(handle)
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.closed || t.job == 0 {
		return fmt.Errorf("Job Object 已关闭")
	}
	if err := windows.AssignProcessToJobObject(t.job, handle); err != nil {
		return fmt.Errorf("将插件进程加入 Job Object 失败：%w", err)
	}
	status, _, _ := procNtResumeProcess.Call(uintptr(handle))
	if status != 0 {
		return fmt.Errorf("恢复插件进程运行失败：NTSTATUS 0x%x", uint32(status))
	}
	return nil
}

func (t *windowsProcessTree) terminate() {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.job != 0 && !t.closed {
		_ = windows.TerminateJobObject(t.job, 1)
	}
}

func (t *windowsProcessTree) close() {
	t.mu.Lock()
	defer t.mu.Unlock()
	if t.closed {
		return
	}
	t.closed = true
	if t.job != 0 {
		_ = windows.CloseHandle(t.job)
		t.job = 0
	}
}
