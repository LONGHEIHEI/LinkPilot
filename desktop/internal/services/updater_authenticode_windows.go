//go:build windows

package services

import (
	"encoding/binary"
	"errors"
	"fmt"
	"os"
	"syscall"
	"time"
	"unsafe"

	"golang.org/x/sys/windows"
)

const trustedInstallerPublisher = "SignPath Foundation"

const (
	// TRUST_E_REVOKED is not declared by x/sys/windows. Together with
	// CRYPT_E_REVOKED it is the only WinVerifyTrust result that proves a
	// certificate was revoked; every other failure from a revocation pass means
	// the check could not be completed, not that the certificate is clean.
	trustERevoked = 0x800B010C

	// The revocation pass reaches CRL and OCSP servers over the network. It runs
	// on the install-and-quit path, so it must not be able to stall the exit.
	revocationCheckTimeout = 20 * time.Second
)

var (
	wintrustDLL                         = windows.NewLazySystemDLL("wintrust.dll")
	wtHelperProvDataFromStateData       = wintrustDLL.NewProc("WTHelperProvDataFromStateData")
	wtHelperGetProvSignerFromChain      = wintrustDLL.NewProc("WTHelperGetProvSignerFromChain")
	wtHelperGetProvCertificateFromChain = wintrustDLL.NewProc("WTHelperGetProvCertFromChain")
)

// cryptProviderCertificate only declares the leading fields of
// CRYPT_PROVIDER_CERT that are required here. Windows owns the pointed-to
// memory until the WinVerifyTrust state is closed.
type cryptProviderCertificate struct {
	Size        uint32
	Certificate *windows.CertContext
}

func verifyDownloadedInstallerAuthenticity(installerPath string) error {
	filePath, err := windows.UTF16PtrFromString(installerPath)
	if err != nil {
		return errors.New("安装包路径无效")
	}
	fileInfo := &windows.WinTrustFileInfo{
		Size:     uint32(unsafe.Sizeof(windows.WinTrustFileInfo{})),
		FilePath: filePath,
	}
	trustData := &windows.WinTrustData{
		Size:                            uint32(unsafe.Sizeof(windows.WinTrustData{})),
		UIChoice:                        windows.WTD_UI_NONE,
		RevocationChecks:                windows.WTD_REVOKE_NONE,
		UnionChoice:                     windows.WTD_CHOICE_FILE,
		FileOrCatalogOrBlobOrSgnrOrCert: unsafe.Pointer(fileInfo),
		StateAction:                     windows.WTD_STATEACTION_VERIFY,
		ProvFlags:                       windows.WTD_CACHE_ONLY_URL_RETRIEVAL | windows.WTD_SAFER_FLAG,
		UIContext:                       windows.WTD_UICONTEXT_INSTALL,
	}
	verifyErr := windows.WinVerifyTrustEx(
		windows.InvalidHWND,
		&windows.WINTRUST_ACTION_GENERIC_VERIFY_V2,
		trustData,
	)
	defer func() {
		trustData.StateAction = windows.WTD_STATEACTION_CLOSE
		_ = windows.WinVerifyTrustEx(
			windows.InvalidHWND,
			&windows.WINTRUST_ACTION_GENERIC_VERIFY_V2,
			trustData,
		)
	}()
	if verifyErr != nil {
		if isUnsignedInstallerError(verifyErr) && !installerHasEmbeddedSignature(installerPath) {
			// Official installers may be published without an Authenticode
			// signature. Their authenticity comes from the Ed25519-signed update
			// manifest plus the installer SHA-256/size checks before this call, so
			// a genuinely unsigned file is not evidence of tampering. A file that
			// carries embedded signature data must still fail verification when
			// WinVerifyTrust reports no valid signature (for example, after the
			// signed content was modified).
			return nil
		}
		return fmt.Errorf("Windows 不信任安装包签名：%w", verifyErr)
	}
	if trustData.StateData == 0 {
		return errors.New("Windows 未返回签名验证状态")
	}

	providerData, _, _ := wtHelperProvDataFromStateData.Call(uintptr(trustData.StateData))
	if providerData == 0 {
		return errors.New("无法读取安装包签名提供程序数据")
	}
	signer, _, _ := wtHelperGetProvSignerFromChain.Call(providerData, 0, 0, 0)
	if signer == 0 {
		return errors.New("安装包没有主签名者")
	}
	providerCertificate, _, _ := wtHelperGetProvCertificateFromChain.Call(signer, 0)
	if providerCertificate == 0 {
		return errors.New("无法读取安装包签名证书")
	}
	certificateRecord, err := readCryptProviderCertificate(providerCertificate)
	if err != nil {
		return err
	}
	certificate := certificateRecord.Certificate
	if certificate == nil {
		return errors.New("安装包签名证书为空")
	}
	publisher, err := certificateSimpleDisplayName(certificate)
	if err != nil {
		return err
	}
	if publisher != trustedInstallerPublisher {
		return fmt.Errorf("安装包发布者不受信任：%q", publisher)
	}
	return checkInstallerRevocation(installerPath)
}

// checkInstallerRevocation re-verifies an installer that already passed the
// offline check above with online CRL/AIA retrieval enabled.
//
// The primary pass deliberately runs offline so a machine without network access
// can still validate a cached signature, but that also means it cannot see the
// SignPath Foundation signing certificate being revoked. This pass supplies only
// that missing signal, so it fails open: an unreachable revocation server is not
// evidence of revocation, and blocking offline updates would be worse than the
// status quo. A definitive revocation result is a hard failure.
func checkInstallerRevocation(installerPath string) error {
	result := make(chan error, 1)
	go func() {
		result <- verifyInstallerRevocationOnline(installerPath)
	}()
	select {
	case err := <-result:
		return err
	case <-time.After(revocationCheckTimeout):
		// The goroutine still runs to completion and closes its own WinTrust
		// state, so abandoning the wait leaks nothing.
		return nil
	}
}

func verifyInstallerRevocationOnline(installerPath string) error {
	filePath, err := windows.UTF16PtrFromString(installerPath)
	if err != nil {
		return nil
	}
	fileInfo := &windows.WinTrustFileInfo{
		Size:     uint32(unsafe.Sizeof(windows.WinTrustFileInfo{})),
		FilePath: filePath,
	}
	trustData := &windows.WinTrustData{
		Size:             uint32(unsafe.Sizeof(windows.WinTrustData{})),
		UIChoice:         windows.WTD_UI_NONE,
		RevocationChecks: windows.WTD_REVOKE_WHOLECHAIN,
		UnionChoice:      windows.WTD_CHOICE_FILE,
		// No WTD_CACHE_ONLY_URL_RETRIEVAL here: fetching the current CRL is the
		// entire point of this pass.
		ProvFlags:                       windows.WTD_SAFER_FLAG | windows.WTD_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
		FileOrCatalogOrBlobOrSgnrOrCert: unsafe.Pointer(fileInfo),
		StateAction:                     windows.WTD_STATEACTION_VERIFY,
		UIContext:                       windows.WTD_UICONTEXT_INSTALL,
	}
	verifyErr := windows.WinVerifyTrustEx(
		windows.InvalidHWND,
		&windows.WINTRUST_ACTION_GENERIC_VERIFY_V2,
		trustData,
	)
	defer func() {
		trustData.StateAction = windows.WTD_STATEACTION_CLOSE
		_ = windows.WinVerifyTrustEx(
			windows.InvalidHWND,
			&windows.WINTRUST_ACTION_GENERIC_VERIFY_V2,
			trustData,
		)
	}()
	if verifyErr == nil {
		return nil
	}
	if isRevokedCertificateError(verifyErr) {
		return fmt.Errorf("安装包签名证书已被吊销：%w", verifyErr)
	}
	return nil
}

func isUnsignedInstallerError(err error) bool {
	var errno syscall.Errno
	if !errors.As(err, &errno) {
		return false
	}
	// Only TRUST_E_NOSIGNATURE means WinVerifyTrust found no valid Authenticode
	// signature. Other trust failures (untrusted root, bad digest, malformed
	// signature, provider/form errors) must remain hard failures.
	return uint32(errno) == uint32(windows.TRUST_E_NOSIGNATURE)
}

// installerHasEmbeddedSignature reports whether the PE file declares an
// Authenticode certificate table (the security data directory). WinVerifyTrust
// can return TRUST_E_NOSIGNATURE both for genuinely unsigned files and for
// signed files whose hashed content or signature blob was modified, so this
// structural check keeps modified signed files fail-closed.
func installerHasEmbeddedSignature(path string) bool {
	file, err := os.Open(path)
	if err != nil {
		return false
	}
	defer file.Close()

	var dosHeader [64]byte
	if _, err := file.ReadAt(dosHeader[:], 0); err != nil ||
		dosHeader[0] != 'M' || dosHeader[1] != 'Z' {
		return false
	}
	peOffset := int64(binary.LittleEndian.Uint32(dosHeader[0x3c:0x40]))
	if peOffset <= 0 {
		return false
	}
	var peHeader [24]byte
	if _, err := file.ReadAt(peHeader[:], peOffset); err != nil ||
		string(peHeader[:4]) != "PE\x00\x00" {
		return false
	}
	optionalHeaderSize := int(binary.LittleEndian.Uint16(peHeader[20:22]))
	optionalOffset := peOffset + 24
	var magicBytes [2]byte
	if _, err := file.ReadAt(magicBytes[:], optionalOffset); err != nil {
		return false
	}
	var dataDirectoryOffset int
	switch binary.LittleEndian.Uint16(magicBytes[:]) {
	case 0x10b:
		dataDirectoryOffset = 96
	case 0x20b:
		dataDirectoryOffset = 112
	default:
		return false
	}
	const securityDirectoryIndex = 4
	if optionalHeaderSize < dataDirectoryOffset+8*(securityDirectoryIndex+1) {
		return false
	}
	var directoryCountBytes [4]byte
	if _, err := file.ReadAt(directoryCountBytes[:], optionalOffset+int64(dataDirectoryOffset-4)); err != nil {
		return false
	}
	if binary.LittleEndian.Uint32(directoryCountBytes[:]) <= securityDirectoryIndex {
		return false
	}
	var securityDirectory [8]byte
	securityOffset := optionalOffset + int64(dataDirectoryOffset+8*securityDirectoryIndex)
	if _, err := file.ReadAt(securityDirectory[:], securityOffset); err != nil {
		return false
	}
	// Both the file offset and size of the WIN_CERTIFICATE table must be set.
	return binary.LittleEndian.Uint32(securityDirectory[:4]) != 0 &&
		binary.LittleEndian.Uint32(securityDirectory[4:]) != 0
}

func isRevokedCertificateError(err error) bool {
	var errno syscall.Errno
	if !errors.As(err, &errno) {
		return false
	}
	switch uint32(errno) {
	case trustERevoked, uint32(windows.CRYPT_E_REVOKED):
		return true
	}
	return false
}

func readCryptProviderCertificate(address uintptr) (cryptProviderCertificate, error) {
	// WinTrust owns this memory until WTD_STATEACTION_CLOSE. ReadProcessMemory
	// copies the two fields we need without treating a Windows uintptr as a Go
	// pointer, keeping both checkptr and go vet guarantees intact.
	var certificate cryptProviderCertificate
	var bytesRead uintptr
	if err := windows.ReadProcessMemory(
		windows.CurrentProcess(),
		address,
		(*byte)(unsafe.Pointer(&certificate)),
		unsafe.Sizeof(certificate),
		&bytesRead,
	); err != nil {
		return cryptProviderCertificate{}, fmt.Errorf("读取安装包签名证书失败：%w", err)
	}
	if bytesRead != unsafe.Sizeof(certificate) {
		return cryptProviderCertificate{}, errors.New("安装包签名证书数据不完整")
	}
	return certificate, nil
}

func certificateSimpleDisplayName(certificate *windows.CertContext) (string, error) {
	characters := windows.CertGetNameString(
		certificate,
		windows.CERT_NAME_SIMPLE_DISPLAY_TYPE,
		0,
		nil,
		nil,
		0,
	)
	if characters <= 1 {
		return "", errors.New("无法读取安装包发布者名称")
	}
	buffer := make([]uint16, characters)
	written := windows.CertGetNameString(
		certificate,
		windows.CERT_NAME_SIMPLE_DISPLAY_TYPE,
		0,
		nil,
		&buffer[0],
		uint32(len(buffer)),
	)
	if written <= 1 {
		return "", errors.New("读取安装包发布者名称失败")
	}
	return windows.UTF16ToString(buffer), nil
}
