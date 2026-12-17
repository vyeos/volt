; Inno Setup script for Volt's Windows installer (volt-windows-x64-setup.exe).
; The release workflow compiles it with Inno Setup 6:
;
;   ISCC.exe /DAppVersion=0.1.0 /DSourceDir=<folder with volt.exe>
;            /DIconFile=<volt.ico> /DOutputDir=<folder> volt.iss
;
; It installs for the current user by default (no admin rights), into
; %LOCALAPPDATA%\Programs\Volt, and offers an all-users install instead. It
; adds a Start menu entry, `volt` on PATH, and an uninstall entry. Volt opens
; no files, so there are no file associations. Uninstalling also closes the
; tray and removes what the app itself added: the tray's Run value and the
; sign-in task.

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist\volt"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif

[Setup]
; Never change AppId: Windows uses it to find an installed Volt to upgrade.
AppId={{6B50B59F-E390-445B-9E09-17A55ED1CDD5}
AppName=Volt
AppVersion={#AppVersion}
AppVerName=Volt {#AppVersion}
AppPublisher=vyeos
AppPublisherURL=https://github.com/vyeos/volt
AppSupportURL=https://github.com/vyeos/volt/issues
AppUpdatesURL=https://github.com/vyeos/volt/releases
DefaultDirName={autopf}\Volt
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesEnvironment=yes
CloseApplications=yes
RestartApplications=no
OutputDir={#OutputDir}
OutputBaseFilename=volt-windows-x64-setup
#ifdef IconFile
SetupIconFile={#IconFile}
#endif
UninstallDisplayIcon={app}\volt.exe
UninstallDisplayName=Volt
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes

[Tasks]
Name: desktopicon; Description: "Create a &desktop shortcut"; GroupDescription: "Additional shortcuts:"; Flags: unchecked

[Files]
Source: "{#SourceDir}\volt.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Volt"; Filename: "{app}\volt.exe"
Name: "{autodesktop}\Volt"; Filename: "{app}\volt.exe"; Tasks: desktopicon

[Registry]
; Win+R "volt".
Root: HKA; Subkey: "Software\Microsoft\Windows\CurrentVersion\App Paths\volt.exe"; ValueType: string; ValueData: "{app}\volt.exe"; Flags: uninsdeletekey

; `volt`, `volt laptop` and `volt --probe` in any new terminal.
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Check: not IsAdminInstallMode and NeedsAddPath(ExpandConstant('{app}'))
Root: HKLM; Subkey: "SYSTEM\CurrentControlSet\Control\Session Manager\Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Check: IsAdminInstallMode and NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\volt.exe"; Description: "Open Volt"; Flags: nowait postinstall skipifsilent
; After an update the app started (silently, with /RELAUNCH=1), start the new version.
Filename: "{app}\volt.exe"; Flags: nowait runasoriginaluser; Check: ShouldRelaunch
; The update closed the tray; start it again if it starts at sign-in.
Filename: "{app}\volt.exe"; Parameters: "--tray"; Flags: nowait runasoriginaluser; Check: TrayAtSignIn

[UninstallRun]
; The tray (`volt --tray`) and any open window.
Filename: "{sys}\taskkill.exe"; Parameters: "/IM volt.exe /F"; Flags: runhidden; RunOnceId: "CloseVolt"
; The sign-in task (src/tasks.rs, SIGN_IN_TASK) would otherwise point at a
; missing volt.exe. Deleting it may need the rights it was made with; if it
; can't, it fails quietly and the task does nothing at sign-in.
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""Volt\Apply settings"" /F"; Flags: runhidden; RunOnceId: "DeleteSignInTask"

[Code]
// The app passes /RELAUNCH=1 when it installs an update (src/family/update.rs).
function ShouldRelaunch: Boolean;
begin
  Result := ExpandConstant('{param:relaunch|0}') = '1';
end;

// The Run value (src/hw/autostart.rs): what starts at sign-in, the tray
// (`volt.exe --tray`) or the window (`volt.exe`). Set by the app, not the installer.
const RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';

function VoltAtSignIn: Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKEY_CURRENT_USER, RunKey, 'Volt', Command)
    and (Pos('volt.exe', Lowercase(Command)) > 0);
end;

function TrayAtSignIn: Boolean;
var
  Command: String;
begin
  Result := RegQueryStringValue(HKEY_CURRENT_USER, RunKey, 'Volt', Command)
    and (Pos('volt.exe', Lowercase(Command)) > 0)
    and (Pos('--tray', Lowercase(Command)) > 0);
end;

function PathKey(var Root: Integer): String;
begin
  if IsAdminInstallMode then begin
    Root := HKEY_LOCAL_MACHINE;
    Result := 'SYSTEM\CurrentControlSet\Control\Session Manager\Environment';
  end else begin
    Root := HKEY_CURRENT_USER;
    Result := 'Environment';
  end;
end;

function NeedsAddPath(Dir: String): Boolean;
var
  Root: Integer;
  Key, Path: String;
begin
  Key := PathKey(Root);
  if not RegQueryStringValue(Root, Key, 'Path', Path) then begin
    Result := True;
    exit;
  end;
  Result := Pos(';' + Uppercase(Dir) + ';', ';' + Uppercase(Path) + ';') = 0;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Root: Integer;
  Key, Path, Dir: String;
  P: Integer;
begin
  if CurUninstallStep <> usPostUninstall then exit;
  if VoltAtSignIn then
    RegDeleteValue(HKEY_CURRENT_USER, RunKey, 'Volt');
  Key := PathKey(Root);
  if not RegQueryStringValue(Root, Key, 'Path', Path) then exit;
  Dir := ExpandConstant('{app}');
  Path := ';' + Path + ';';
  P := Pos(';' + Uppercase(Dir) + ';', Uppercase(Path));
  if P = 0 then exit;
  Delete(Path, P, Length(Dir) + 1);
  Path := Copy(Path, 2, Length(Path) - 2);
  RegWriteExpandStringValue(Root, Key, 'Path', Path);
end;
