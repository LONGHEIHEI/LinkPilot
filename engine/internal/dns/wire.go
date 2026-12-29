package dns

import (
	"crypto/rand"
	"encoding/binary"
	"fmt"
	"net"
	"strings"
	"time"

	"golang.org/x/net/idna"
)

type RecordType string

const (
	RecordA     RecordType = "A"
	RecordAAAA  RecordType = "AAAA"
	RecordTXT   RecordType = "TXT"
	RecordSVCB  RecordType = "SVCB"
	RecordHTTPS RecordType = "HTTPS"

	dnsTypeA     uint16 = 1
	dnsTypeTXT   uint16 = 16
	dnsTypeAAAA  uint16 = 28
	dnsTypeSVCB  uint16 = 64
	dnsTypeHTTPS uint16 = 65
)

// rawRecord carries an upstream RDATA answer for record types the engine
// cannot interpret (HTTPS/SVCB/TXT) so the wire listener can relay it verbatim.
type rawRecord struct {
	Name []byte
	Type uint16
	TTL  time.Duration
	Data []byte
}

type wireAnswer struct {
	Addresses []string
	Address   string
	TTL       time.Duration
	Raw       []rawRecord
}

type truncatedResponseError struct{}

func (truncatedResponseError) Error() string { return "DNS response is truncated" }

// responseCodeError preserves non-NOERROR DNS response codes so the loopback
// listener can relay NXDOMAIN/SERVFAIL semantics to system clients.
type responseCodeError struct {
	Code int
}

func (e responseCodeError) Error() string {
	return fmt.Sprintf("DNS response code %d", e.Code)
}

func normalizeRecordType(value RecordType) (RecordType, uint16, error) {
	switch RecordType(strings.ToUpper(strings.TrimSpace(string(value)))) {
	case "", RecordA:
		return RecordA, dnsTypeA, nil
	case RecordAAAA:
		return RecordAAAA, dnsTypeAAAA, nil
	case RecordTXT:
		return RecordTXT, dnsTypeTXT, nil
	case RecordSVCB:
		return RecordSVCB, dnsTypeSVCB, nil
	case RecordHTTPS:
		return RecordHTTPS, dnsTypeHTTPS, nil
	default:
		return "", 0, fmt.Errorf("unsupported DNS record type %q", value)
	}
}

func normalizeDomain(value string) (string, error) {
	raw := strings.TrimSuffix(strings.TrimSpace(value), ".")
	ascii, err := idna.Lookup.ToASCII(raw)
	if err != nil {
		return "", fmt.Errorf("convert domain to IDNA: %w", err)
	}
	name := strings.ToLower(ascii)
	if name == "" || len(name) > 253 {
		return "", fmt.Errorf("invalid domain length")
	}
	for _, label := range strings.Split(name, ".") {
		if len(label) == 0 || len(label) > 63 {
			return "", fmt.Errorf("invalid DNS label length")
		}
		if label[0] == '-' || label[len(label)-1] == '-' {
			return "", fmt.Errorf("DNS label cannot start or end with a hyphen")
		}
		for _, character := range []byte(label) {
			if character >= 'a' && character <= 'z' ||
				character >= '0' && character <= '9' ||
				character == '-' {
				continue
			}
			return "", fmt.Errorf("domain must use ASCII or IDNA form")
		}
	}
	return name, nil
}

func buildQuery(domain string, recordType uint16) ([]byte, uint16, error) {
	name, err := normalizeDomain(domain)
	if err != nil {
		return nil, 0, err
	}
	var idBytes [2]byte
	if _, err := rand.Read(idBytes[:]); err != nil {
		return nil, 0, fmt.Errorf("generate DNS query ID: %w", err)
	}
	queryID := binary.BigEndian.Uint16(idBytes[:])
	packet := make([]byte, 12, 12+len(name)+6)
	binary.BigEndian.PutUint16(packet[0:2], queryID)
	binary.BigEndian.PutUint16(packet[2:4], 0x0100)
	binary.BigEndian.PutUint16(packet[4:6], 1)
	for _, label := range strings.Split(name, ".") {
		packet = append(packet, byte(len(label)))
		packet = append(packet, label...)
	}
	packet = append(packet, 0)
	packet = binary.BigEndian.AppendUint16(packet, recordType)
	packet = binary.BigEndian.AppendUint16(packet, 1)
	return packet, queryID, nil
}

func parseResponse(packet []byte, queryID uint16, recordType uint16) (wireAnswer, error) {
	if len(packet) < 12 {
		return wireAnswer{}, fmt.Errorf("short DNS response")
	}
	if binary.BigEndian.Uint16(packet[0:2]) != queryID {
		return wireAnswer{}, fmt.Errorf("mismatched DNS response ID")
	}
	flags := binary.BigEndian.Uint16(packet[2:4])
	if flags&0x8000 == 0 {
		return wireAnswer{}, fmt.Errorf("DNS packet is not a response")
	}
	if flags&0x0200 != 0 {
		return wireAnswer{}, truncatedResponseError{}
	}
	if code := int(flags & 0x000f); code != 0 {
		return wireAnswer{}, responseCodeError{Code: code}
	}

	questionCount := int(binary.BigEndian.Uint16(packet[4:6]))
	answerCount := int(binary.BigEndian.Uint16(packet[6:8]))
	offset := 12
	var err error
	for range questionCount {
		offset, err = skipName(packet, offset)
		if err != nil || offset+4 > len(packet) {
			return wireAnswer{}, fmt.Errorf("malformed DNS question")
		}
		offset += 4
	}

	rawMode := isRawRecordType(recordType)
	hasRaw := false
	var best wireAnswer
	for range answerCount {
		nameOffset := offset
		offset, err = skipName(packet, offset)
		if err != nil || offset+10 > len(packet) {
			return wireAnswer{}, fmt.Errorf("malformed DNS answer")
		}
		answerType := binary.BigEndian.Uint16(packet[offset : offset+2])
		class := binary.BigEndian.Uint16(packet[offset+2 : offset+4])
		ttlSeconds := binary.BigEndian.Uint32(packet[offset+4 : offset+8])
		length := int(binary.BigEndian.Uint16(packet[offset+8 : offset+10]))
		offset += 10
		if length < 0 || offset+length > len(packet) {
			return wireAnswer{}, fmt.Errorf("truncated DNS answer data")
		}
		data := packet[offset : offset+length]
		offset += length
		if class != 1 || answerType != recordType {
			continue
		}
		if rawMode {
			if !validRawRecordData(recordType, data) {
				continue
			}
			owner, _, nameErr := expandWireName(packet, nameOffset, 0)
			if nameErr != nil {
				return wireAnswer{}, fmt.Errorf("malformed DNS answer name")
			}
			ttl := time.Duration(ttlSeconds) * time.Second
			if !hasRaw || ttl < best.TTL {
				best.TTL = ttl
				hasRaw = true
			}
			if len(best.Raw) < 32 {
				best.Raw = append(best.Raw, rawRecord{
					Name: append([]byte(nil), owner...),
					Type: answerType,
					TTL:  ttl,
					Data: append([]byte(nil), data...),
				})
			}
			continue
		}

		var ip net.IP
		switch {
		case recordType == dnsTypeA && length == net.IPv4len:
			ip = net.IP(data).To4()
			if isFakeIPv4(ip) {
				continue
			}
		case recordType == dnsTypeAAAA && length == net.IPv6len:
			ip = net.IP(data)
		default:
			continue
		}
		if ip == nil {
			continue
		}
		if len(best.Addresses) < 32 {
			best.Addresses = append(best.Addresses, ip.String())
		}
		ttl := time.Duration(ttlSeconds) * time.Second
		if best.Address == "" || ttl < best.TTL {
			best.Address, best.TTL = ip.String(), ttl
		}
	}
	if rawMode {
		return best, nil
	}
	if best.Address == "" {
		return wireAnswer{}, fmt.Errorf("DNS response has no requested address record")
	}
	return best, nil
}

func isRawRecordType(recordType uint16) bool {
	switch recordType {
	case dnsTypeTXT, dnsTypeSVCB, dnsTypeHTTPS:
		return true
	default:
		return false
	}
}

func validRawRecordData(recordType uint16, data []byte) bool {
	switch recordType {
	case dnsTypeTXT:
		return validTXTData(data)
	case dnsTypeSVCB, dnsTypeHTTPS:
		return validSVCBData(data)
	default:
		return false
	}
}

// validTXTData checks the length-prefixed character-string framing without
// altering the payload.
func validTXTData(data []byte) bool {
	if len(data) == 0 {
		return false
	}
	for offset := 0; offset < len(data); {
		length := int(data[offset])
		offset++
		if offset+length > len(data) {
			return false
		}
		offset += length
	}
	return true
}

// validSVCBData validates the SVCB/HTTPS wire layout and rejects compressed
// TargetName pointers: RFC 9460 forbids compression in RDATA, and a copied
// pointer would point into the upstream packet rather than the response we
// build for the client.
func validSVCBData(data []byte) bool {
	if len(data) < 3 {
		return false
	}
	offset := 2
	terminated := false
	for labels := 0; labels <= 128; labels++ {
		if offset >= len(data) {
			return false
		}
		length := int(data[offset])
		if length == 0 {
			offset++
			terminated = true
			break
		}
		if length&0xc0 != 0 || length > 63 {
			return false
		}
		offset++
		if offset+length > len(data) {
			return false
		}
		offset += length
	}
	if !terminated {
		return false
	}
	for offset < len(data) {
		if offset+4 > len(data) {
			return false
		}
		paramLength := int(binary.BigEndian.Uint16(data[offset+2 : offset+4]))
		offset += 4
		if offset+paramLength > len(data) {
			return false
		}
		offset += paramLength
	}
	return true
}

// expandWireName decodes a possibly compressed DNS name into an uncompressed
// wire-format name (including the trailing root label).
func expandWireName(packet []byte, offset int, depth int) ([]byte, int, error) {
	if depth > 8 {
		return nil, 0, fmt.Errorf("DNS compression pointer loop")
	}
	var name []byte
	next := -1
	for steps := 0; steps <= 128; steps++ {
		if offset >= len(packet) {
			return nil, 0, fmt.Errorf("truncated DNS name")
		}
		length := int(packet[offset])
		switch {
		case length == 0:
			if next < 0 {
				next = offset + 1
			}
			name = append(name, 0)
			if len(name) > 255 {
				return nil, 0, fmt.Errorf("DNS name too long")
			}
			return name, next, nil
		case length&0xc0 == 0xc0:
			if offset+1 >= len(packet) {
				return nil, 0, fmt.Errorf("truncated DNS compression pointer")
			}
			pointer := (length&0x3f)<<8 | int(packet[offset+1])
			if pointer >= len(packet) {
				return nil, 0, fmt.Errorf("invalid DNS compression pointer")
			}
			suffix, _, err := expandWireName(packet, pointer, depth+1)
			if err != nil {
				return nil, 0, err
			}
			name = append(name, suffix...)
			if len(name) > 255 {
				return nil, 0, fmt.Errorf("DNS name too long")
			}
			if next < 0 {
				next = offset + 2
			}
			return name, next, nil
		case length&0xc0 != 0 || length > 63:
			return nil, 0, fmt.Errorf("invalid DNS label")
		default:
			offset++
			if offset+length > len(packet) {
				return nil, 0, fmt.Errorf("truncated DNS label")
			}
			name = append(name, byte(length))
			name = append(name, packet[offset:offset+length]...)
			if len(name) > 255 {
				return nil, 0, fmt.Errorf("DNS name too long")
			}
			offset += length
		}
	}
	return nil, 0, fmt.Errorf("too many DNS labels")
}

func cloneRawRecords(records []rawRecord) []rawRecord {
	if len(records) == 0 {
		return nil
	}
	cloned := make([]rawRecord, len(records))
	for index, record := range records {
		cloned[index] = record
		cloned[index].Name = append([]byte(nil), record.Name...)
		cloned[index].Data = append([]byte(nil), record.Data...)
	}
	return cloned
}

func skipName(packet []byte, offset int) (int, error) {
	for labels := 0; labels <= 128; labels++ {
		if offset >= len(packet) {
			return 0, fmt.Errorf("truncated DNS name")
		}
		length := int(packet[offset])
		switch {
		case length == 0:
			return offset + 1, nil
		case length&0xc0 == 0xc0:
			if offset+1 >= len(packet) {
				return 0, fmt.Errorf("truncated DNS compression pointer")
			}
			pointer := (length&0x3f)<<8 | int(packet[offset+1])
			if pointer >= len(packet) {
				return 0, fmt.Errorf("invalid DNS compression pointer")
			}
			return offset + 2, nil
		case length&0xc0 != 0 || length > 63:
			return 0, fmt.Errorf("invalid DNS label")
		default:
			offset++
			if offset+length > len(packet) {
				return 0, fmt.Errorf("truncated DNS label")
			}
			offset += length
		}
	}
	return 0, fmt.Errorf("too many DNS labels")
}

func isFakeIPv4(ip net.IP) bool {
	value := ip.To4()
	return value != nil && value[0] == 198 && (value[1] == 18 || value[1] == 19)
}
