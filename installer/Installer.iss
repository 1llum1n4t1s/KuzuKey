#define MyAppName "KuzuKey"
#define MyAppVersion "1.1.8"
#define MyAppPublisher "Kagayoi"
#define MyAppURL "https://github.com/1llum1n4t1s/KuzuKey/"
#define MyAppNumericVersion Copy(MyAppVersion, 1, Pos("-", MyAppVersion + "-") - 1)
#define SharedVersion ReadIni(AddBackslash(SourcePath) + "..\crates\shared\Cargo.toml", "package", "version")
#if SharedVersion != MyAppVersion
  #error crates/shared の版と MyAppVersion が違います
#endif
#define ExeHash(str Name) GetSHA256OfFile(AddBackslash(SourcePath) + "..\build\" + Name)

[Setup]
AppId={{6C095DB7-0AB3-40A5-A019-F2AD31F8810D}
AllowCancelDuringInstall=no
CloseApplications=no
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={cm:NameAndVersion,{#MyAppName},{#MyAppVersion}}
UninstallDisplayName={#MyAppName}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}
AppUpdatesURL={#MyAppURL}
VersionInfoVersion={#MyAppNumericVersion}
VersionInfoProductName={#MyAppName}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Setup
DefaultDirName={autopf}\{#MyAppName}
UsePreviousAppDir=no
DisableDirPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
OutputDir=../build
OutputBaseFilename=kuzukey-setup
SolidCompression=yes
LZMAUseSeparateProcess=yes
LZMANumBlockThreads=4
WizardStyle=modern
PrivilegesRequired=admin
SetupIconFile=../crates/client/res/kuzukey.ico
UninstallDisplayIcon={app}\kuzukey-settings.exe
WizardSmallImageFile=../frontend/src-tauri/icons/128x128@2x.png
WizardImageFile=wizard-image.png
#ifdef Sign
SignTool=sigilune
SignedUninstaller=yes
#endif

[Languages]
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Files]
Source: "../build/Dictionary/*"; DestDir: "{app}\Dictionary-{#MyAppVersion}"; Flags: ignoreversion recursesubdirs uninsneveruninstall; AfterInstall: FlushBundled
Source: "../build/EmojiDictionary/*"; DestDir: "{app}\EmojiDictionary-{#MyAppVersion}"; Flags: ignoreversion recursesubdirs uninsneveruninstall; AfterInstall: FlushBundled
Source: "../build/Gloss/*"; DestDir: "{app}\Gloss-{#MyAppVersion}"; Flags: ignoreversion recursesubdirs uninsneveruninstall; AfterInstall: FlushBundled
Source: "../build/*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs; Excludes: "kuzukey-setup.exe,launcher.exe,\kuzukey-settings.exe,\kuzukey-server.exe,\ui.exe,\kuzukey_windows.dll,\x86,\Dictionary,\EmojiDictionary,\Gloss"; BeforeInstall: StopResidentsOnce; AfterInstall: FlushInstalled
Source: "../NOTICE.md"; DestDir: "{app}"; Flags: ignoreversion; AfterInstall: FlushInstalled
Source: "../build/launcher.exe"; DestDir: "{app}"; Flags: ignoreversion; BeforeInstall: BeginReplacingExes; AfterInstall: FlushInstalled
Source: "../build/kuzukey-settings.exe"; DestDir: "{app}"; Flags: ignoreversion; AfterInstall: FlushInstalled
Source: "../build/kuzukey-server.exe"; DestDir: "{app}"; Flags: ignoreversion; AfterInstall: FlushInstalled
Source: "../build/ui.exe"; DestDir: "{app}"; Flags: ignoreversion; AfterInstall: FlushInstalled
Source: "./KuzuKey Startup.xml"; Flags: dontcopy noencryption
Source: "./KuzuKey Update.xml"; Flags: dontcopy noencryption
Source: "../build/kuzukey_windows.dll"; DestDir: "{app}"; DestName: "kuzukey.dll"; Flags: ignoreversion regserver 64bit; BeforeInstall: SetAsideImeDll('kuzukey.dll'); AfterInstall: FlushInstalled
Source: "../build/x86/kuzukey_windows.dll"; DestDir: "{app}"; DestName: "kuzukey32.dll"; Flags: ignoreversion regserver 32bit; BeforeInstall: SetAsideImeDll('kuzukey32.dll'); AfterInstall: FlushInstalled

[Icons]
Name: "{autoprograms}\{#MyAppName}"; Filename: "{app}\kuzukey-settings.exe"

[InstallDelete]
Type: filesandordirs; Name: "{app}\ui.exe.WebView2"; Check: IsKuzuKeyInstalled
Type: files; Name: "{app}\kuzukey_windows.dll"; Check: IsKuzuKeyInstalled
Type: filesandordirs; Name: "{app}\x86"; Check: IsKuzuKeyInstalled
Type: files; Name: "{app}\Update\kuzukey-setup-*"; Check: not IsUpdateMode

[Run]
Filename: "{sys}\icacls.exe"; \
  Parameters: """{app}\kuzukey.dll"" /grant ""*S-1-15-2-1:(RX)"""; \
  Description: "Grant Permission"; \
  Flags: runhidden postinstall runascurrentuser
Filename: "{sys}\icacls.exe"; \
  Parameters: """{app}\kuzukey32.dll"" /grant ""*S-1-15-2-1:(RX)"""; \
  Description: "Grant Permission"; \
  Flags: runhidden postinstall runascurrentuser

[UninstallDelete]
Type: files; Name: "{app}\zenz.gguf"
Type: files; Name: "{app}\launch.vbs"
Type: files; Name: "{app}\reopen-settings"
Type: files; Name: "{app}\update.vbs"
Type: filesandordirs; Name: "{app}\ui.exe.WebView2"
Type: filesandordirs; Name: "{app}\Update"
Type: filesandordirs; Name: "{app}\Dictionary*"
Type: filesandordirs; Name: "{app}\EmojiDictionary*"
Type: filesandordirs; Name: "{app}\Gloss*"
Type: files; Name: "{app}\kuzukey*.dll.*.old"

[UninstallRun]
Filename: "{sys}\schtasks.exe"; \
  Parameters: "/Delete /TN ""KuzuKey Startup"" /F"; \
  Flags: runhidden runascurrentuser; RunOnceId: "DeleteStartupTask"
Filename: "{sys}\schtasks.exe"; \
  Parameters: "/Delete /TN ""KuzuKey Update"" /F"; \
  Flags: runhidden runascurrentuser; RunOnceId: "DeleteUpdateTask"

[Code]
type
  TIoStatus = record
    Status, Information: Int64;
  end;

var
  InstallCompleted: Boolean;
  OldAppDir: String;
  SetupMutexHandle: THandle;
  InstanceMutexHandle: THandle;
  Refused: Boolean;
  ReopenSessions: String;
  BundledInUse: Boolean;
  ResidentsStopped: Boolean;
  OldDll64, OldDll32: String;

function KernelCreateMutex(Attributes: Integer; InitialOwner: BOOL; Name: String): THandle;
  external 'CreateMutexW@kernel32.dll stdcall';
function KernelCloseHandle(Handle: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';
function KernelReleaseMutex(Handle: THandle): BOOL;
  external 'ReleaseMutex@kernel32.dll stdcall';
function KernelWaitForSingleObject(Handle: THandle; Milliseconds: DWORD): DWORD;
  external 'WaitForSingleObject@kernel32.dll stdcall';
function KernelCreateFile(Name: String; Access, ShareMode: DWORD; Attributes: Integer; Disposition, Flags: DWORD; Template: Integer): THandle;
  external 'CreateFileW@kernel32.dll stdcall';
function NtFlushBuffersFileEx(Handle: THandle; Flags: DWORD; Parameters: Integer; ParametersSize: DWORD; var IoStatus: TIoStatus): Integer;
  external 'NtFlushBuffersFileEx@ntdll.dll stdcall';

function IsKuzuKeyInstalled: Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\kuzukey-server.exe'));
end;

function AcquireInstanceMutex: Boolean;
var
  Handle: THandle;
  State: DWORD;
begin
  Result := InstanceMutexHandle <> 0;
  if Result then
    Exit;
  Handle := KernelCreateMutex(0, False, 'Global\KuzuKeySetupInstance');
  if Handle = 0 then
    Exit;
  State := KernelWaitForSingleObject(Handle, 0);
  Result := (State = 0) or (State = $80);
  if Result then
    InstanceMutexHandle := Handle
  else
    KernelCloseHandle(Handle);
end;

procedure ReleaseInstanceMutex;
begin
  if InstanceMutexHandle = 0 then
    Exit;
  KernelReleaseMutex(InstanceMutexHandle);
  KernelCloseHandle(InstanceMutexHandle);
  InstanceMutexHandle := 0;
end;

function BusyMessage: String;
begin
  Result := '{#MyAppName} の別のインストールかアンインストールが実行中です。終わってから、もう一度実行してください。';
end;

function InitializeUninstall: Boolean;
begin
  Result := AcquireInstanceMutex;
  if not Result then
    SuppressibleMsgBox(BusyMessage, mbError, MB_OK, IDOK);
end;

function PreviousAppDir: String;
begin
  if not RegQueryStringValue(HKLM64, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{6C095DB7-0AB3-40A5-A019-F2AD31F8810D}_is1', 'Inno Setup: App Path', Result) then
    Result := '';
end;

function InitializeSetup: Boolean;
begin
  OldAppDir := PreviousAppDir;
  Result := True;
end;

procedure StopKuzuKeyProcesses(const AppDir: String);
var
  Locator, Service, Processes, Process: Variant;
  ExePath: String;
  I: Integer;
begin
  try
    Locator := CreateOleObject('WbemScripting.SWbemLocator');
    Service := Locator.ConnectServer('.', 'root\cimv2');
    Processes := Service.ExecQuery('SELECT * FROM Win32_Process WHERE Name = ''launcher.exe'' OR Name = ''kuzukey-server.exe'' OR Name = ''ui.exe'' OR Name = ''kuzukey-settings.exe''');
    for I := 0 to Processes.Count - 1 do
    begin
      try
        Process := Processes.ItemIndex(I);
        if not VarIsNull(Process.ExecutablePath) then
        begin
          ExePath := Process.ExecutablePath;
          if CompareText(ExtractFileDir(ExePath), AppDir) = 0 then
          begin
            Log('Stopping process: ' + ExePath);
            if CompareText(ExtractFileName(ExePath), 'kuzukey-settings.exe') = 0 then
              ReopenSessions := ReopenSessions + IntToStr(Process.SessionId) + ',';
            Process.Terminate();
          end;
        end;
      except
        Log('Failed to stop a process: ' + GetExceptionMessage);
      end;
    end;
    Sleep(2000);
  except
    Log('Failed to enumerate processes: ' + GetExceptionMessage);
  end;
end;

function CmdLineContains(Param: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
  begin
    if CompareText(ParamStr(I), Param) = 0 then
    begin
      Result := True;
      Exit;
    end;
  end;
end;

function IsUpdateMode: Boolean;
begin
  Result := CmdLineContains('/KUZUKEYUPDATE');
end;

procedure StopResidents;
begin
  StopKuzuKeyProcesses(ExpandConstant('{app}'));
  ResidentsStopped := True;
end;

procedure StopResidentsOnce;
begin
  if IsKuzuKeyInstalled and not ResidentsStopped then
    StopResidents;
end;

procedure ScheduleDelete(const Path: String);
begin
  try
    RestartReplace(Path, '');
  except
    Log('Failed to schedule deletion: ' + Path + ': ' + GetExceptionMessage);
  end;
end;

function UnusedOldPath(const Path: String): String;
var
  I: Integer;
begin
  I := 1;
  while FileOrDirExists(Path + '.' + IntToStr(I) + '.old') do
    I := I + 1;
  Result := Path + '.' + IntToStr(I) + '.old';
end;

function RenameWithRetry(const Source, Dest: String): Boolean;
var
  I: Integer;
begin
  for I := 1 to 5 do
  begin
    Result := RenameFile(Source, Dest);
    if Result then
      Exit;
    Sleep(500);
  end;
  Log('Failed to rename: ' + Source + ' -> ' + Dest);
end;

procedure DisplaceLockedFile(const Path: String);
var
  OldPath: String;
begin
  if not FileExists(Path) or DeleteFile(Path) then
    Exit;
  OldPath := UnusedOldPath(Path);
  if RenameFile(Path, OldPath) then
    ScheduleDelete(OldPath)
  else
    Log('Failed to rename a locked file: ' + Path);
end;

procedure DisplaceImeDlls;
begin
  DisplaceLockedFile(ExpandConstant('{app}\kuzukey.dll'));
  DisplaceLockedFile(ExpandConstant('{app}\kuzukey32.dll'));
end;

procedure SetAsideImeDll(const Name: String);
var
  Path, OldPath: String;
begin
  Path := ExpandConstant('{app}\') + Name;
  if not FileExists(Path) then
    Exit;
  OldPath := UnusedOldPath(Path);
  if not RenameWithRetry(Path, OldPath) then
    Exit;
  if Name = 'kuzukey.dll' then
    OldDll64 := OldPath
  else
    OldDll32 := OldPath;
end;

procedure DiscardImeDll(const OldPath: String);
begin
  if (OldPath <> '') and not DeleteFile(OldPath) then
    ScheduleDelete(OldPath);
end;

procedure RestoreImeDll(const Name, OldPath: String; Is64Bit: Boolean);
var
  Path: String;
begin
  if OldPath = '' then
    Exit;
  Path := ExpandConstant('{app}\') + Name;
  if not FileExists(Path) and not RenameWithRetry(OldPath, Path) then
    Exit;
  try
    RegisterServer(Is64Bit, Path, False);
  except
    Log('Failed to register: ' + Path + ': ' + GetExceptionMessage);
  end;
end;

function FlushFile(const Path: String; Flags: DWORD): Boolean;
var
  Handle: THandle;
  Invalid: Integer;
  IoStatus: TIoStatus;
begin
  Invalid := -1;
  Handle := KernelCreateFile(Path, $40000000, 7, 0, 3, 0, 0);
  Result := Handle <> THandle(Invalid);
  if Result then
  begin
    Result := NtFlushBuffersFileEx(Handle, Flags, 0, 0, IoStatus) = 0;
    KernelCloseHandle(Handle);
  end;
  if not Result then
    Log('Failed to flush: ' + Path);
end;

procedure FlushInstalled;
begin
  FlushFile(ExpandConstant(CurrentFilename), 0);
end;

procedure FlushBundled;
begin
  if BundledInUse or not FlushFile(ExpandConstant(CurrentFilename), 2) then
    FlushInstalled;
end;

procedure BeginReplacingExes;
begin
  StopResidents;
  if IsKuzuKeyInstalled then
    BundledInUse := True;
end;

procedure DiscardOldImeDlls(const Name: String);
var
  Found: TFindRec;
begin
  if not FindFirst(ExpandConstant('{app}\') + Name + '.*.old', Found) then
    Exit;
  try
    repeat
      DiscardImeDll(ExpandConstant('{app}\') + Found.Name);
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

procedure DiscardOtherBundledDirs(const Name: String);
var
  Found: TFindRec;
  Path: String;
begin
  if not FindFirst(ExpandConstant('{app}\') + Name + '*', Found) then
    Exit;
  try
    repeat
      if (Found.Attributes and FILE_ATTRIBUTE_DIRECTORY <> 0) and (CompareText(Found.Name, Name + '-{#MyAppVersion}') <> 0) then
      begin
        Path := ExpandConstant('{app}\') + Found.Name;
        if not DelTree(Path, True, True, True) then
          Log('Failed to delete: ' + Path);
      end;
    until not FindNext(Found);
  finally
    FindClose(Found);
  end;
end;

function IsOurExe(const Name, Hash: String): Boolean;
begin
  try
    Result := CompareText(GetSHA256OfFile(ExpandConstant('{app}\') + Name), Hash) = 0;
  except
    Result := False;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  AppDir: String;
begin
  Refused := not AcquireInstanceMutex;
  if Refused then
  begin
    Result := BusyMessage;
    Exit;
  end;
  AppDir := ExpandConstant('{app}');
  if CompareText(AppDir, ExpandConstant('{commonpf64}\{#MyAppName}')) <> 0 then
  begin
    Result := '{#MyAppName} は ' + ExpandConstant('{commonpf64}\{#MyAppName}') + ' 以外には導入できません。';
    Exit;
  end;
  if SetupMutexHandle = 0 then
    SetupMutexHandle := KernelCreateMutex(0, False, 'Global\KuzuKeySetup');
  BundledInUse := DirExists(AppDir + '\Dictionary-{#MyAppVersion}')
    or DirExists(AppDir + '\EmojiDictionary-{#MyAppVersion}')
    or DirExists(AppDir + '\Gloss-{#MyAppVersion}');
  if IsKuzuKeyInstalled and (BundledInUse or not IsUpdateMode) then
    StopResidents;
  if (OldAppDir <> '') and (CompareText(OldAppDir, AppDir) <> 0) and FileExists(OldAppDir + '\kuzukey-server.exe') then
    StopKuzuKeyProcesses(OldAppDir)
  else
    OldAppDir := '';
  Result := '';
end;

procedure RemoveOldInstall;
var
  ResultCode: Integer;
  Params: String;
begin
  if OldAppDir = '' then
    Exit;
  Params := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "' + ExpandConstant('{app}\remove-old-install.ps1') + '" -Dir "' + OldAppDir + '"';
  if ExecAsOriginalUser(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'), Params, '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
    Log('remove-old-install.ps1 exit=' + IntToStr(ResultCode))
  else
    Log('remove-old-install.ps1 could not be started');
end;

function UninstallNeedRestart(): Boolean;
begin
  Result := True;
end;

function RegisterTask(const TaskName: String): Boolean;
var
  TaskXmlPath: string;
  TaskXmlContentAnsi: AnsiString;
  TaskXmlContent: String;
  ResultCode: Integer;
begin
  ExtractTemporaryFile(TaskName + '.xml');
  TaskXmlPath := ExpandConstant('{tmp}\') + TaskName + '.xml';

  LoadStringFromFile(TaskXmlPath, TaskXmlContentAnsi)

  TaskXmlContent := String(TaskXmlContentAnsi);

  StringChange(TaskXmlContent, 'PATH_TO_LAUNCHER', ExpandConstant('{app}\launcher.exe'));
  TaskXmlContentAnsi := AnsiString(TaskXmlContent);
  SaveStringToFile(TaskXmlPath, TaskXmlContentAnsi, False);

  Result := Exec(ExpandConstant('{sys}\schtasks.exe'), '/Create /F /TN "' + TaskName + '" /XML "' + TaskXmlPath + '"', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) and (ResultCode = 0);
  if not Result then
  begin
    Log('Failed to create the task ' + TaskName + ': ' + IntToStr(ResultCode));
    SuppressibleMsgBox('ログオン時に起動するタスクを登録できませんでした。{#MyAppName} をインストールし直してください。', mbError, MB_OK, IDOK);
  end;
end;

procedure SchTasks(const Params: String);
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\schtasks.exe'), Params, '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

procedure RunTasks;
begin
  if SetupMutexHandle <> 0 then
  begin
    KernelCloseHandle(SetupMutexHandle);
    SetupMutexHandle := 0;
  end;
  SchTasks('/Run /TN "KuzuKey Update"');
  SchTasks('/Run /TN "KuzuKey Startup"');
end;

procedure UpdateInputMethod(const Action: String);
var
  ResultCode: Integer;
  Exe, Params: String;
  Started: Boolean;
begin
  Exe := ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe');
  Params := '-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "' + ExpandConstant('{app}\ime-tip.ps1') + '" -Action ' + Action;
  if IsUninstaller then
    Started := Exec(Exe, Params, '', SW_HIDE, ewWaitUntilTerminated, ResultCode)
  else
    Started := ExecAsOriginalUser(Exe, Params, '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  if Started then
    Log('ime-tip.ps1 ' + Action + ' exit=' + IntToStr(ResultCode))
  else
    Log('ime-tip.ps1 ' + Action + ' could not be started');
end;

procedure MarkSettingsReopen;
var
  Marker: String;
begin
  Marker := ExpandConstant('{app}\reopen-settings');
  if ReopenSessions <> '' then
    SaveStringToFile(Marker, ReopenSessions, False)
  else
    DeleteFile(Marker);
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  StartupRegistered, UpdateRegistered: Boolean;
begin
  if CurStep = ssPostInstall then
  begin
    InstallCompleted := True;
    DiscardOldImeDlls('kuzukey.dll');
    DiscardOldImeDlls('kuzukey32.dll');
    if OldAppDir <> '' then
    begin
      SchTasks('/Delete /TN "KuzuKey Startup" /F');
      SchTasks('/Delete /TN "KuzuKey Update" /F');
    end;
    RemoveOldInstall;
    StartupRegistered := RegisterTask('KuzuKey Startup');
    UpdateRegistered := RegisterTask('KuzuKey Update');
    if StartupRegistered then
      DeleteFile(ExpandConstant('{app}\launch.vbs'));
    if UpdateRegistered then
      DeleteFile(ExpandConstant('{app}\update.vbs'));
    MarkSettingsReopen;
    RunTasks;
    if not IsUpdateMode then
      UpdateInputMethod('Add');
    if IsOurExe('kuzukey-server.exe', '{#ExeHash("kuzukey-server.exe")}')
      and IsOurExe('ui.exe', '{#ExeHash("ui.exe")}')
      and IsOurExe('kuzukey-settings.exe', '{#ExeHash("kuzukey-settings.exe")}') then
    begin
      DiscardOtherBundledDirs('Dictionary');
      DiscardOtherBundledDirs('EmojiDictionary');
      DiscardOtherBundledDirs('Gloss');
      DeleteFile(ExpandConstant('{app}\zenz.gguf'));
    end;
    ReleaseInstanceMutex;
  end;
end;

procedure DeinitializeSetup;
begin
  if Refused then
    Exit;
  if not InstallCompleted then
  begin
    RestoreImeDll('kuzukey.dll', OldDll64, True);
    RestoreImeDll('kuzukey32.dll', OldDll32, False);
    if (SetupMutexHandle <> 0) and not BundledInUse then
    begin
      DelTree(ExpandConstant('{app}\Dictionary-{#MyAppVersion}'), True, True, True);
      DelTree(ExpandConstant('{app}\EmojiDictionary-{#MyAppVersion}'), True, True, True);
      DelTree(ExpandConstant('{app}\Gloss-{#MyAppVersion}'), True, True, True);
      RemoveDir(ExpandConstant('{app}'));
    end;
  end;
  if not InstallCompleted and (IsUpdateMode or (SetupMutexHandle <> 0)) then
    RunTasks;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if CurPageID = wpFinished then
    WizardForm.RunList.Visible := False;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    UpdateInputMethod('Remove');
    StopKuzuKeyProcesses(ExpandConstant('{app}'));
  end;

  if CurUninstallStep = usPostUninstall then
  begin
    DisplaceImeDlls;
    if DirExists(ExpandConstant('{app}')) then
      ScheduleDelete(ExpandConstant('{app}'));
  end;
end;