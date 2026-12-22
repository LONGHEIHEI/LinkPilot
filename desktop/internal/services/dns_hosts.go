package services

import (
	"fmt"
	"net"
	"sort"
	"strings"
)

const maxDNSHosts = 512

// DNSHost is one custom local DNS override (exact domain -> IPv4/IPv6).
// Multiple hosts entries may share a domain to return several addresses.
type DNSHost struct {
	Domain string `json:"domain"`
	IP     string `json:"ip"`
}

func normalizeDNSHosts(values []DNSHost) ([]DNSHost, error) {
	if len(values) > maxDNSHosts {
		return nil, fmt.Errorf("最多可配置 %d 条自定义 Hosts 映射", maxDNSHosts)
	}
	result := make([]DNSHost, 0, len(values))
	seen := make(map[string]bool, len(values))
	for index, value := range values {
		domain, err := normalizeDNSHostDomain(value.Domain)
		if err != nil {
			return nil, fmt.Errorf("第 %d 条 Hosts 映射：%w", index+1, err)
		}
		ipText := strings.TrimSpace(value.IP)
		if ipText == "" {
			return nil, fmt.Errorf("第 %d 条 Hosts 映射（%s）：请输入 IPv4 或 IPv6 地址", index+1, domain)
		}
		ip := net.ParseIP(ipText)
		if ip == nil || strings.Contains(ipText, "%") || ip.IsUnspecified() || ip.IsMulticast() || ip.IsLinkLocalUnicast() {
			return nil, fmt.Errorf("第 %d 条 Hosts 映射（%s）：IP 地址无效，请输入合法单播 IPv4 或 IPv6 地址", index+1, domain)
		}
		if ipv4 := ip.To4(); ipv4 != nil {
			ipText = ipv4.String()
		} else {
			ipText = ip.String()
		}
		key := domain + "\x00" + ipText
		if seen[key] {
			continue
		}
		seen[key] = true
		result = append(result, DNSHost{Domain: domain, IP: ipText})
	}
	sort.SliceStable(result, func(i, j int) bool {
		if result[i].Domain != result[j].Domain {
			return result[i].Domain < result[j].Domain
		}
		return result[i].IP < result[j].IP
	})
	return result, nil
}

func normalizeDNSHostDomain(value string) (string, error) {
	domain := strings.TrimSuffix(strings.TrimSpace(value), ".")
	if domain == "" {
		return "", fmt.Errorf("域名不能为空")
	}
	if strings.Contains(domain, "*") {
		return "", fmt.Errorf("Hosts 仅支持精确域名，不支持通配符")
	}
	if len(domain) > 253 {
		return "", fmt.Errorf("域名过长")
	}
	if strings.ContainsAny(domain, " \t\r\n/\\:@?#%") {
		return "", fmt.Errorf("域名格式无效")
	}
	if net.ParseIP(domain) != nil || strings.Trim(domain, "0123456789.") == "" {
		return "", fmt.Errorf("请输入域名而不是 IP 地址")
	}
	labels := strings.Split(domain, ".")
	for _, label := range labels {
		if len(label) == 0 || len(label) > 63 || label[0] == '-' || label[len(label)-1] == '-' {
			return "", fmt.Errorf("域名格式无效")
		}
		for _, character := range label {
			if character >= 'A' && character <= 'Z' {
				continue
			}
			if character >= 'a' && character <= 'z' ||
				character >= '0' && character <= '9' ||
				character == '-' {
				continue
			}
			return "", fmt.Errorf("域名格式无效")
		}
	}
	return strings.ToLower(domain), nil
}
