package services

import (
	"context"
	"errors"
	"reflect"
	"strings"
	"testing"
)

func TestResolveTUNDNSDomainRuleHostsBootstrapsOnlyDoHHostnamesOnce(t *testing.T) {
	rules := []DNSDomainRule{
		{Domain: "example.com", Server: "https://DNS.Google./dns-query"},
		{Domain: "sub.example.com", Server: "https://dns.google/custom"},
		{Domain: "ip.example", Server: "https://1.1.1.1/dns-query"},
		{Domain: "dot.example", Server: "tls://1.1.1.1"},
		{Domain: "tcp.example", Server: "tcp://1.1.1.1"},
	}
	adapter := AdapterView{Name: "Ethernet", Address: "192.0.2.10", SourceIPv6: "2001:db8::10"}
	var requests []string
	lookup := func(_ context.Context, host, kind string) (dnsResolveResult, error) {
		requests = append(requests, host+"/"+kind)
		switch kind {
		case "A":
			return dnsResolveResult{Address: "8.8.8.8", Addresses: []string{"8.8.8.8", "8.8.4.4"}}, nil
		case "AAAA":
			return dnsResolveResult{Address: "2001:4860:4860::8888", Addresses: []string{"2001:4860:4860::8888"}}, nil
		default:
			return dnsResolveResult{}, errors.New("unexpected record type")
		}
	}
	got, err := resolveTUNDNSDomainRuleHosts(context.Background(), adapter, rules, lookup)
	if err != nil {
		t.Fatal(err)
	}
	want := map[string][]string{
		"dns.google": {"8.8.8.8", "8.8.4.4", "2001:4860:4860::8888"},
	}
	if !reflect.DeepEqual(got, want) {
		t.Fatalf("resolved hosts = %#v, want %#v", got, want)
	}
	wantRequests := []string{"dns.google/A", "dns.google/AAAA"}
	if !reflect.DeepEqual(requests, wantRequests) {
		t.Fatalf("bootstrap requests = %#v, want %#v", requests, wantRequests)
	}
}

func TestResolveTUNDNSDomainRuleHostsFiltersAdapterFamilyAndSurfacesFailures(t *testing.T) {
	rules := []DNSDomainRule{{Domain: "example.com", Server: "https://dns.google/dns-query"}}
	lookup := func(_ context.Context, _ string, kind string) (dnsResolveResult, error) {
		switch kind {
		case "A":
			return dnsResolveResult{Address: "192.0.2.53", Addresses: []string{"0.0.0.0", "2001:db8::53"}}, nil
		case "AAAA":
			return dnsResolveResult{Address: "2001:db8::53"}, nil
		default:
			return dnsResolveResult{}, errors.New("unexpected record type")
		}
	}

	var kinds []string
	ipv4, err := resolveTUNDNSDomainRuleHosts(context.Background(), AdapterView{Name: "Ethernet", Address: "192.0.2.10"}, rules,
		func(ctx context.Context, host, kind string) (dnsResolveResult, error) {
			kinds = append(kinds, kind)
			return lookup(ctx, host, kind)
		})
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(kinds, []string{"A"}) {
		t.Fatalf("IPv4 bootstrap record types = %#v", kinds)
	}
	if !reflect.DeepEqual(ipv4, map[string][]string{"dns.google": {"192.0.2.53"}}) {
		t.Fatalf("IPv4 resolved hosts = %#v", ipv4)
	}

	kinds = nil
	ipv6, err := resolveTUNDNSDomainRuleHosts(context.Background(), AdapterView{Name: "Ethernet", SourceIPv6: "2001:db8::10"}, rules,
		func(ctx context.Context, host, kind string) (dnsResolveResult, error) {
			kinds = append(kinds, kind)
			return lookup(ctx, host, kind)
		})
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(kinds, []string{"AAAA"}) {
		t.Fatalf("IPv6 bootstrap record types = %#v", kinds)
	}
	if !reflect.DeepEqual(ipv6, map[string][]string{"dns.google": {"2001:db8::53"}}) {
		t.Fatalf("IPv6 resolved hosts = %#v", ipv6)
	}

	partial, err := resolveTUNDNSDomainRuleHosts(context.Background(),
		AdapterView{Name: "Ethernet", Address: "192.0.2.10", SourceIPv6: "2001:db8::10"}, rules,
		func(_ context.Context, _ string, kind string) (dnsResolveResult, error) {
			if kind == "A" {
				return dnsResolveResult{}, errors.New("v4 timeout")
			}
			return dnsResolveResult{Address: "2001:4860:4860::8888"}, nil
		})
	if err != nil {
		t.Fatal(err)
	}
	if !reflect.DeepEqual(partial, map[string][]string{"dns.google": {"2001:4860:4860::8888"}}) {
		t.Fatalf("partial resolved hosts = %#v", partial)
	}

	_, err = resolveTUNDNSDomainRuleHosts(context.Background(), AdapterView{Name: "Ethernet"}, rules, lookup)
	if err == nil || !strings.Contains(err.Error(), "地址族") {
		t.Fatalf("adapter without family error = %v", err)
	}
	_, err = resolveTUNDNSDomainRuleHosts(context.Background(),
		AdapterView{Name: "Ethernet", Address: "192.0.2.10", SourceIPv6: "2001:db8::10"}, rules,
		func(_ context.Context, _ string, kind string) (dnsResolveResult, error) {
			return dnsResolveResult{}, errors.New(kind + " failed")
		})
	if err == nil || !strings.Contains(err.Error(), "dns.google") ||
		!strings.Contains(err.Error(), "引导解析失败") || !strings.Contains(err.Error(), "A failed") {
		t.Fatalf("bootstrap failure = %v", err)
	}
}
