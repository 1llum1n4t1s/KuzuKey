@REM net use Z: "\\vmware-host\Shared Folders" /persistent:yes
regsvr32.exe "D:\Dev\Kuzukey\build\kuzukey_windows.dll" /u /s
regsvr32.exe "D:\Dev\Kuzukey\build\x86\kuzukey_windows.dll" /u /s
start D:\Dev\Kuzukey\build\launcher.exe
regsvr32.exe "D:\Dev\Kuzukey\build\kuzukey_windows.dll" /s
regsvr32.exe "D:\Dev\Kuzukey\build\x86\kuzukey_windows.dll" /s