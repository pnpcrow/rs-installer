# Studio 사용자별 네이티브 패키지

Windows x64에서 저장소 루트를 열고 PowerShell로 실행하세요. 첫 번째 명령은 릴리스 빌드를 만들고, 두 번째 명령은 이미 빌드한 실행 파일을 사용합니다. 원하는 명령 하나만 실행하면 됩니다.

```powershell
.\examples\studio-msi\build.ps1
.\examples\studio-msi\build.ps1 -RsiPath .\target\release\rsi.exe
```

결과물은 `dist\dev.pnpcrow.rs-studio-msi-0.11.1-user.msi`와 `dist\dev.pnpcrow.rs-studio-msi-0.11.1-setup.exe`입니다. 빌드 스크립트는 지정한 실행 파일을 패키지 안에 `rsi.exe`로 넣고 같은 파일로 EXE와 MSI를 빌드합니다. [서명 설정](../../docs/signing.md)에 따라 개발 키 또는 배포 인증서를 사용합니다. 빌드 과정에서 MSI를 설치하지 않습니다.

- 필수 모듈 `core`에는 Studio와 CLI가 포함됩니다. Studio를 실행하려면 Microsoft Edge WebView2 Runtime이 필요합니다.
- 선택 모듈 `guide`는 기본적으로 설치되며 `docs\README.md`에서 설명서를 열 수 있습니다.
- 설치 폴더는 `%LOCALAPPDATA%\Programs\RS Installer Studio MSI`이고 시작 메뉴 이름은 `RS Installer Studio MSI`입니다. [EXE 예제](../studio/installer.json)와 제품 ID, 폴더, 바로 가기를 분리했습니다.
- 두 형식에서 같은 테마와 단계 설정을 사용합니다. 이 예제에서는 네이티브 파일 관리를 유지하기 위해 `hooks.js`는 비워 둡니다.
