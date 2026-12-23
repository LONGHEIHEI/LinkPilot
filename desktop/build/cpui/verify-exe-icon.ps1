# Verifies that a Windows executable embeds the expected icon resource.
#
# Reads the executable through the Win32 resource APIs (never loads or runs
# it), reconstructs the ICO bytes from RT_GROUP_ICON + RT_ICON, and compares
# them byte-for-byte with the expected master icon.ico. Used by package.ps1
# after cargo builds linkpilot-ui.exe, because Windows shortcuts, Start Menu
# entries, taskbar buttons and Explorer use the executable icon resource rather
# than any in-app bitmap.
param(
    [Parameter(Mandatory=$true)][string]$Exe,
    [Parameter(Mandatory=$true)][string]$Icon
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    throw "Executable not found for icon verification: $Exe"
}
if (-not (Test-Path -LiteralPath $Icon -PathType Leaf)) {
    throw "Expected icon not found for verification: $Icon"
}
$ExePath = (Resolve-Path -LiteralPath $Exe).Path
$IconPath = (Resolve-Path -LiteralPath $Icon).Path

if (-not ('LinkPilotExeIcon' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class LinkPilotExeIcon {
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr LoadLibraryExW(string lpFileName, IntPtr hFile, uint dwFlags);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern bool FreeLibrary(IntPtr hModule);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr FindResourceW(IntPtr hModule, IntPtr lpName, IntPtr lpType);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr LoadResource(IntPtr hModule, IntPtr hResInfo);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern IntPtr LockResource(IntPtr hResData);
    [DllImport("kernel32.dll", SetLastError = true)]
    static extern uint SizeofResource(IntPtr hModule, IntPtr hResInfo);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool EnumResourceNamesW(IntPtr hModule, IntPtr lpszType, EnumResNameProc lpEnumFunc, IntPtr lParam);

    delegate bool EnumResNameProc(IntPtr hModule, IntPtr lpszType, IntPtr lpszName, IntPtr lParam);

    const int RT_ICON = 3;
    const int RT_GROUP_ICON = 14;

    static byte[] ReadResource(IntPtr module, int type, int id) {
        IntPtr info = FindResourceW(module, new IntPtr(id), new IntPtr(type));
        if (info == IntPtr.Zero) {
            throw new Exception("missing resource type=" + type + " id=" + id + " (Win32 error " + Marshal.GetLastWin32Error() + ")");
        }
        uint size = SizeofResource(module, info);
        if (size == 0) {
            throw new Exception("empty resource type=" + type + " id=" + id);
        }
        IntPtr data = LoadResource(module, info);
        if (data == IntPtr.Zero) {
            throw new Exception("LoadResource failed type=" + type + " id=" + id + " (Win32 error " + Marshal.GetLastWin32Error() + ")");
        }
        IntPtr locked = LockResource(data);
        if (locked == IntPtr.Zero) {
            throw new Exception("LockResource failed type=" + type + " id=" + id);
        }
        byte[] buffer = new byte[size];
        Marshal.Copy(locked, buffer, 0, (int)size);
        return buffer;
    }

    static byte[] BuildIco(IntPtr module, int groupId) {
        byte[] group = ReadResource(module, RT_GROUP_ICON, groupId);
        if (group.Length < 6) {
            throw new Exception("RT_GROUP_ICON #" + groupId + " is too short: " + group.Length + " bytes");
        }
        int count = BitConverter.ToUInt16(group, 4);
        if (count <= 0 || group.Length < 6 + count * 14) {
            throw new Exception("RT_GROUP_ICON #" + groupId + " has invalid entry count " + count);
        }
        byte[][] entries = new byte[count][];
        byte[][] images = new byte[count][];
        for (int i = 0; i < count; i++) {
            int offset = 6 + i * 14;
            byte[] entry = new byte[16];
            Array.Copy(group, offset, entry, 0, 12);
            int bytesInRes = BitConverter.ToInt32(group, offset + 8);
            int iconId = BitConverter.ToUInt16(group, offset + 12);
            entries[i] = entry;
            images[i] = ReadResource(module, RT_ICON, iconId);
            if (images[i].Length != bytesInRes) {
                throw new Exception("RT_ICON #" + iconId + " size " + images[i].Length + " does not match RT_GROUP_ICON entry size " + bytesInRes);
            }
        }
        int nextOffset = 6 + 16 * count;
        for (int i = 0; i < count; i++) {
            int length = images[i].Length;
            entries[i][12] = (byte)(nextOffset & 0xff);
            entries[i][13] = (byte)((nextOffset >> 8) & 0xff);
            entries[i][14] = (byte)((nextOffset >> 16) & 0xff);
            entries[i][15] = (byte)((nextOffset >> 24) & 0xff);
            nextOffset += length;
        }
        using (System.IO.MemoryStream stream = new System.IO.MemoryStream(nextOffset)) {
            System.IO.BinaryWriter writer = new System.IO.BinaryWriter(stream);
            writer.Write((ushort)0);
            writer.Write((ushort)1);
            writer.Write((ushort)count);
            for (int i = 0; i < count; i++) {
                writer.Write(entries[i]);
            }
            for (int i = 0; i < count; i++) {
                writer.Write(images[i]);
            }
            writer.Flush();
            return stream.ToArray();
        }
    }

    // Returns the ICO bytes for every RT_GROUP_ICON, ordered by resource ID.
    public static List<byte[]> ReadIcons(string path) {
        IntPtr module = LoadLibraryExW(path, IntPtr.Zero, 0x2 | 0x20);
        if (module == IntPtr.Zero) {
            throw new Exception("LoadLibraryEx failed for " + path + " (Win32 error " + Marshal.GetLastWin32Error() + ")");
        }
        try {
            List<int> groupIds = new List<int>();
            EnumResourceNamesW(module, new IntPtr(RT_GROUP_ICON), delegate(IntPtr hm, IntPtr type, IntPtr name, IntPtr lParam) {
                long value = name.ToInt64();
                if ((value >> 16) == 0) {
                    groupIds.Add((int)value);
                }
                return true;
            }, IntPtr.Zero);
            groupIds.Sort();
            List<byte[]> icons = new List<byte[]>();
            foreach (int groupId in groupIds) {
                icons.Add(BuildIco(module, groupId));
            }
            return icons;
        } finally {
            FreeLibrary(module);
        }
    }
}
'@
}

try {
    $icons = [LinkPilotExeIcon]::ReadIcons($ExePath)
} catch {
    throw "Could not read the Windows icon resource from $ExePath`: $($_.Exception.Message)"
}
if ($icons.Count -eq 0) {
    throw "$ExePath has no RT_GROUP_ICON resource, so Windows shortcuts and Explorer cannot show the LinkPilot icon"
}

$actual = [byte[]]$icons[0]
$expected = [System.IO.File]::ReadAllBytes($IconPath)
$same = ($actual.Length -eq $expected.Length)
if ($same) {
    for ($i = 0; $i -lt $actual.Length; $i++) {
        if ($actual[$i] -ne $expected[$i]) {
            $same = $false
            break
        }
    }
}
if (-not $same) {
    throw "Embedded executable icon does not match $IconPath (embedded $($actual.Length) bytes, expected $($expected.Length) bytes)"
}

Write-Host "[cpui-package] verified embedded icon resource: $ExePath matches $IconPath ($($actual.Length) bytes)"
