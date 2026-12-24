//go:build !windows

package proxy

func defaultProcessTableSource() processTableSource {
	return processTableSource{}
}
