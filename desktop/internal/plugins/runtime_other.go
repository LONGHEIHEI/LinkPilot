//go:build !windows && !unix

package plugins

import "os/exec"

type noopProcessTree struct{}

func newProcessTree(runtimePolicy) (processTree, error) {
	return noopProcessTree{}, nil
}

func (noopProcessTree) configure(*exec.Cmd)    {}
func (noopProcessTree) attach(*exec.Cmd) error { return nil }
func (noopProcessTree) terminate()             {}
func (noopProcessTree) close()                 {}
