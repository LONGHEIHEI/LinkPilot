// Command hypomux-cpui-setup is the small elevated/headless setup transaction
// helper embedded in the CPUI NSIS installer. It is staged only under
// %TEMP%\...\payload and is never installed into the application directory.
// All transaction, ACL, rollback and payload-integrity rules live in
// desktop/internal/setup.
package main

import (
	"os"

	"github.com/Hypostasis-Cat/HypoMux/desktop/internal/setup"
)

func main() {
	os.Exit(setup.Run(os.Args[1:], os.Stdout))
}
