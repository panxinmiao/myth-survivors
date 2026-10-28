[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$taskRoot = [IO.Path]::GetFullPath((Join-Path $PSScriptRoot '..'))
$taskExe = Join-Path $taskRoot 'target\release\myth-survivors.exe'
if (-not (Test-Path -LiteralPath $taskExe -PathType Leaf)) { throw 'Build the release game first.' }
$taskShell = New-Object -ComObject WScript.Shell
$taskLinkPath = Join-Path $taskRoot '启动游戏.lnk'
$taskLink = $taskShell.CreateShortcut($taskLinkPath)
$taskLink.TargetPath = $taskExe
$taskLink.WorkingDirectory = $taskRoot
$taskLink.IconLocation = "$taskExe,0"
$taskLink.Description = 'Myth Survivors'
$taskLink.WindowStyle = 1
$taskLink.Save()

# WScript.Shell does not expose the Shell property store. Match the shortcut's
# explicit identity to the process identity instead of relying on Shell heuristics.
if (-not ('MythSurvivors.ShortcutIdentity' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;

namespace MythSurvivors
{
    public static class ShortcutIdentity
    {
        [StructLayout(LayoutKind.Sequential, Pack = 4)]
        private struct PropertyKey
        {
            public Guid FormatId;
            public uint PropertyId;
        }

        [StructLayout(LayoutKind.Sequential)]
        private struct CountedArray
        {
            public uint Count;
            public IntPtr Values;
        }

        [StructLayout(LayoutKind.Explicit)]
        private struct VariantData
        {
            [FieldOffset(0)] public IntPtr StringValue;
            [FieldOffset(0)] public long IntegerValue;
            [FieldOffset(0)] public CountedArray ArrayValue;
        }

        // The counted-array union preserves native PROPVARIANT size/alignment
        // on both 32-bit and 64-bit PowerShell hosts.
        [StructLayout(LayoutKind.Sequential)]
        private struct PropVariant
        {
            public ushort Type;
            public ushort Reserved1;
            public ushort Reserved2;
            public ushort Reserved3;
            public VariantData Data;
        }

        [ComImport]
        [Guid("886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99")]
        [InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
        private interface IPropertyStore
        {
            [PreserveSig] int GetCount(out uint count);
            [PreserveSig] int GetAt(uint index, out PropertyKey key);
            [PreserveSig] int GetValue(ref PropertyKey key, out PropVariant value);
            [PreserveSig] int SetValue(ref PropertyKey key, ref PropVariant value);
            [PreserveSig] int Commit();
        }

        [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
        private static extern int SHGetPropertyStoreFromParsingName(
            string path, IntPtr bindContext, uint flags, ref Guid interfaceId,
            [MarshalAs(UnmanagedType.Interface)] out IPropertyStore store);

        [DllImport("ole32.dll")]
        private static extern int PropVariantClear(ref PropVariant value);

        private static PropertyKey AppIdKey()
        {
            // PKEY_AppUserModel_ID, documented in Propkey.h.
            return new PropertyKey {
                FormatId = new Guid("9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"),
                PropertyId = 5
            };
        }

        private static void Check(int result, string operation)
        {
            if (result < 0)
                throw new COMException(operation + " failed (HRESULT 0x" +
                    result.ToString("X8") + ").", result);
        }

        private static IPropertyStore Open(string path, uint flags)
        {
            Guid interfaceId = typeof(IPropertyStore).GUID;
            IPropertyStore store;
            Check(SHGetPropertyStoreFromParsingName(path, IntPtr.Zero, flags,
                ref interfaceId, out store), "Open shortcut property store: " + path);
            return store;
        }

        public static string WriteAndVerify(string path, string appId)
        {
            PropertyKey key = AppIdKey();
            IPropertyStore store = Open(path, 2); // GPS_READWRITE
            PropVariant value = new PropVariant();
            try
            {
                value.Type = 31; // VT_LPWSTR; PropVariantClear owns this allocation.
                value.Data.StringValue = Marshal.StringToCoTaskMemUni(appId);
                Check(store.SetValue(ref key, ref value), "Set System.AppUserModel.ID");
                Check(store.Commit(), "Commit shortcut System.AppUserModel.ID");
            }
            finally
            {
                Check(PropVariantClear(ref value), "Clear written AppID PROPVARIANT");
                Marshal.FinalReleaseComObject(store);
            }

            // Reopen the saved file: an in-memory SetValue is not proof that the
            // property was persisted to the shortcut used by Explorer.
            store = Open(path, 0); // GPS_DEFAULT, read-only
            value = new PropVariant();
            try
            {
                Check(store.GetValue(ref key, out value), "Read saved System.AppUserModel.ID");
                if (value.Type != 31)
                    throw new InvalidOperationException("Saved shortcut AppID has unexpected variant type " + value.Type + ".");
                string actual = Marshal.PtrToStringUni(value.Data.StringValue);
                if (!String.Equals(actual, appId, StringComparison.Ordinal))
                    throw new InvalidOperationException("Saved shortcut AppID mismatch: expected '" +
                        appId + "', read '" + actual + "'.");
                return actual;
            }
            finally
            {
                Check(PropVariantClear(ref value), "Clear read AppID PROPVARIANT");
                Marshal.FinalReleaseComObject(store);
            }
        }
    }
}
'@
}
$taskAppId = [MythSurvivors.ShortcutIdentity]::WriteAndVerify($taskLinkPath, 'Myth.Survivors')
Write-Output "Created 启动游戏.lnk (direct GUI executable; saved AppUserModelID verified: $taskAppId)."
