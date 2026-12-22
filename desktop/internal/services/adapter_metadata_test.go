package services

import (
	"reflect"
	"testing"
)

func TestNormalizeAdapterDNSServersIgnoresUnusableEntries(t *testing.T) {
	got := normalizeAdapterDNSServers([]string{
		"169.254.169.254",
		"2606:4700:4700::1111",
		"2001:4860:4860::8888",
		"fe80::1%14",
		"0.0.0.0",
		"224.0.0.1",
		"not-an-ip",
		"2001:4860:4860::8888",
		"",
	})
	want := []string{"2606:4700:4700::1111", "2001:4860:4860::8888", "fe80::1%14"}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("normalizeAdapterDNSServers() = %#v, want %#v", got, want)
	}

	if onlyLinkLocal := normalizeAdapterDNSServers([]string{"169.254.169.254"}); len(onlyLinkLocal) != 0 {
		t.Fatalf("link-local IPv4 DNS was not ignored: %#v", onlyLinkLocal)
	}
}
