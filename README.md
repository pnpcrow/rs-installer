# RS Installer Studio

**한 프로젝트에서 Windows용 EXE와 MSI를 함께 만드세요.** RS Installer Studio는 Rust로 만든 설치 패키지 제작 도구입니다. 화면 편집기에서 설치 단계를 구성하고, JavaScript로 앱별 설치 동작을 작성하고, CLI로 같은 프로젝트의 빌드와 서명 검증을 자동화할 수 있습니다.

[**최신 버전 다운로드**](https://github.com/pnpcrow/rs-installer/releases/latest) · [첫 프로젝트 만들기](#첫-프로젝트-만들기) · [CLI와 JavaScript](docs/authoring.md) · [EXE·MSI 기능표](docs/msi.md)

Windows 10/11 x64에서 **EXE 또는 MSI 중 하나만** 설치하면 됩니다. 두 파일은 같은 마법사를 열고 같은 앱으로 등록됩니다. 그래픽 화면에는 Microsoft Edge WebView2 Runtime이 필요합니다. JavaScript 엔진은 내장되어 있어 Node.js를 따로 설치할 필요가 없습니다.

> **v0.8.0 서명 안내** · 이 버전은 개발용 자체 서명 인증서를 사용합니다. Windows가 게시자를 신뢰하지 않을 수 있습니다. [릴리스의 SHA-256 체크섬](https://github.com/pnpcrow/rs-installer/releases/tag/v0.8.0)과 [서명 안내](docs/signing.md)를 확인하세요.

![테마와 단계별 문구를 편집하는 Studio](docs/studio.png)

## 설치 프로젝트에서 할 수 있는 일

- **[한 설치 파일에 여러 언어 담기](docs/languages.md)** · 새 설치는 Windows 표시 언어, 영어, 목록의 첫 언어 순으로 선택합니다. 첫 화면의 드롭다운에서 언어를 바꿀 수 있고 유지 관리 시 이전 선택을 기억합니다.
- **선택한 모듈만 다운로드** · 언어 팩이나 대용량 자료를 [OTA 모듈](docs/remote.md)로 지정하면 설치 중에 필요한 파일만 받고 SHA-256을 확인합니다.
- **설치 PC에서 소스 빌드** · 사용자 동의를 받은 뒤 검증한 소스 ZIP을 빌드하고 지정한 결과물만 설치합니다.
- **다운로드 서버 검증** · v0.9.0부터 OTA 파일과 소스 ZIP은 로컬 테스트를 포함해 HTTPS로만 받습니다. 기본적으로 Windows 인증서 저장소를 사용하며 모듈별로 [서버 인증서 또는 사설 CA 인증서](docs/remote.md#https-인증서-내장)를 지정해 EXE와 MSI에 넣을 수도 있습니다.
- **기존 앱 유지 관리** · 설치된 버전을 감지해 복구, 재설치, 업데이트, 다운그레이드를 안내합니다. [설정 이전 규칙](docs/maintenance.md)과 [업데이트 후 앱 재실행](docs/autoupdate.md)도 구성할 수 있습니다.
- **[다른 설치 도구에서 전환](docs/migration.md)** · 기존 앱을 확인하고 사용자 동의를 받은 뒤 같은 경로에 설치합니다. 선택한 파일만 정리하거나, 이전 EXE 제거 프로그램 또는 MSI 제품 제거를 사용할 수 있습니다.
- **시스템 구성 요소 배포** · 모든 사용자용 패키지에 [Windows 서비스](docs/msi.md#win32-서비스)와 [드라이버 파일](docs/drivers.md)을 포함할 수 있습니다. 드라이버 적용에는 별도 관리자 작업이 필요합니다.

## 설치 화면 디자인

설치할 앱의 EXE를 확인할 수 있으면 마지막 화면에 **바탕화면에 실행 아이콘 만들기**가 기본으로 체크됩니다. [바로가기 설정](docs/authoring.md#바탕화면-실행-아이콘)에서 실행 파일과 아이콘 이름을 지정할 수 있습니다.

업데이트·복구·재설치·다운그레이드 중 설치기가 실행 중인 앱을 종료하면 완료 화면에 **앱 다시 시작**이 기본으로 선택됩니다. 체크를 해제하면 앱을 열지 않고 마칩니다. [종료 및 재시작 조건](docs/maintenance.md#실행-중인-앱-종료와-재시작)에서 실행 파일 선택과 대기 시간 설정을 확인하세요.

Studio의 **스크립트 → 로그인 시 자동 실행**에서 [`startup(ctx)`로 실행 파일과 인수](docs/authoring.md#로그인-시-자동-실행)를 지정하세요. 사용자가 설치 완료 화면에서 **시스템 실행시 자동으로 실행**을 선택하면 다음 Windows 로그인부터 앱이 실행됩니다.

새 프로젝트는 주황색 페리스 테마로 시작합니다. 사이드바의 너비는 모든 단계에서 창의 38%로 유지됩니다. **디자인 → 전체 테마 → 포스터**를 선택하면 일러스트 옆에 설명과 버튼을 배치할 수 있습니다. [설치 화면과 앱 아이콘](docs/themes.md)에서 크롬리스 창, 배경 이미지, 자동 아이콘 선택과 테마 8종을 살펴보세요.

![창 제목 표시줄을 숨긴 Studio 설치 마법사의 포스터 화면](docs/studio-setup.png)

**디자인 → 사용권 계약 추가**를 누르면 시작 화면 다음에 [최종 사용자 사용권 계약(EULA)](docs/eula.md)이 들어갑니다. 한국어·영어 기본 문안을 수정하거나 자체 약관을 불러올 수 있습니다. 긴 약관은 끝까지 스크롤해야 동의할 수 있고, 동의하기 전에는 다음 단계로 진행할 수 없습니다.

## 첫 프로젝트 만들기

빌드 환경은 Windows 10/11 x64, Rust stable MSVC, Visual Studio C++ Build Tools와 Windows SDK입니다. 그래픽 화면은 Microsoft Edge WebView2 Runtime을 사용합니다. 로컬 서명에는 Windows PowerShell 5.1과 .NET Framework 4.8이 필요합니다.

```powershell
cargo build --release --locked
$rsi = (Resolve-Path .\target\release\rsi.exe).Path
& $rsi init .\demo --id dev.example.notes --name 'Notes'
& $rsi studio .\demo
```

1. `demo\payload\`에 배포할 파일을 넣습니다. 생성된 `README.txt`는 예제 파일입니다.
2. Studio에서 게시자와 버전을 입력하고, 모듈과 설치 단계를 편집합니다. 왼쪽 목록에서 단계를 끌어 순서를 바꿀 수 있습니다. 테마, 문구, 버튼, 스크립트를 수정한 뒤 미리 보기에서 흐름을 확인합니다.
3. **검증** 후 **빌드**를 누르면 `demo\dist`에 `dev.example.notes-1.0.0-setup.exe`와 `dev.example.notes-1.0.0-user.msi`가 생성됩니다. CLI에서는 `rsi build .\demo --both`를 사용합니다. 한 형식만 필요하면 Studio의 동시 빌드를 해제하거나 CLI에서 `--both`를 생략합니다.

`rsi.exe`를 더블클릭하면 현재 폴더의 프로젝트를 열거나 `%LOCALAPPDATA%\RSInstaller\Projects\MyApp`에 시작용 프로젝트를 준비합니다. 영어 원문으로 시작하려면 `init`에 `--language en`을 추가합니다. 한글 프로젝트에 영어를 추가하려면 **다국어 → + → English**를 선택하고 **기본 문구 채우기**로 시작하세요.

## Windows Installer 패키지 만들기

```powershell
& $rsi init .\office --id dev.example.office --name 'Office Tools' --package-format msi --scope machine
& $rsi studio .\office
& $rsi plan .\office
& $rsi build .\office --both
```

현재 사용자용은 `--scope user`를 사용하세요. [MSI 제작과 서비스 배포](docs/msi.md)에는 지원 범위, 모듈 선택, 버전 변경 및 복구 절차가 있습니다. [제조사 드라이버 패키지](docs/drivers.md)는 INF와 CAT를 검증하고 `rsi driver`로 적용 계획을 확인합니다.

## 사용자용 EXE와 MSI의 모듈 설치 방식

| 모듈 | 동작 | 예시 |
| --- | --- | --- |
| `local` | 제작 시 파일·폴더를 압축해 패키지에 포함 | 필수 실행 파일 |
| `download` | 선택 시 HTTPS로 받고 SHA-256을 대조한 뒤 파일 또는 ZIP 설치 | 언어 팩, 모델, 선택 자료 |
| `build` | 소스 ZIP을 검증하고 설치 PC에서 명시한 명령을 실행한 뒤 지정한 결과만 설치 | 네이티브 도구, 호스트별 빌드 |

선택한 모듈의 의존성을 먼저 처리합니다. 해시를 검증하고 모듈 준비가 끝나면 일회용 다운로드와 빌드 디렉터리를 삭제합니다. `prefetch`로 입력을 준비한 뒤 `--offline`으로 설치할 수 있습니다. **소스 빌드 명령은 현재 사용자의 권한으로 실행됩니다.** 소스, 의존성, 명령을 신뢰할 수 있는 경우에만 동의하세요. [OTA와 소스 빌드 설정](docs/remote.md)에 설정 예제와 제한을 정리했습니다.

## CLI로 자동화하기

Studio와 CLI는 `installer.json`과 `hooks.js`를 공유합니다. 다음 예시는 PowerShell 7에서 실행합니다. AI 에이전트는 `schema`를 읽고 `apply`에 JSON을 전달한 뒤 `plan` 결과로 선택 모듈과 실행할 명령을 확인할 수 있습니다.

```powershell
& $rsi schema
'{"app":{"version":"1.1.0","publisher":"Example"},"theme":{"accent":"#087E69"}}' | & $rsi apply .\demo
& $rsi validate .\demo
& $rsi plan .\demo
$build = & $rsi --json build .\demo --both | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw '빌드 실패' }
foreach ($file in $build.exe, $build.msi) {
    & $rsi verify $file.output --certificate-sha256 $file.signature.certificate_sha256
}
```

## 기존 앱을 다시 설치할 때

EXE와 MSI를 열거나 `rsi install`로 실행하면 기존 앱과 설치 파일의 버전을 비교합니다. `rsi plan`으로 변경 없이 작업을 미리 확인할 수 있습니다.

| 기존 앱 | 기본 작업 | 처리 방식 |
| --- | --- | --- |
| 없음 | 설치 | 선택한 모듈과 기본 설정 설치 |
| 다른 설치 도구로 설치한 앱이 [전환 규칙](docs/migration.md)과 일치 | 이전 설치 전환 | 기존 폴더를 고정하고 동의를 받아 전환 |
| 낮은 버전 | 업데이트 | 기존 설정 유지. 사용자용 공통 엔진은 JS로 설정 변환 가능 |
| 같은 버전 | 리페어 또는 재설치 | 리페어는 누락 항목만 복원. 재설치는 설정을 남기고 프로그램 파일 교체 |
| 높은 버전 | 롤백 | 이전 버전을 설치하고 현재 설정 유지. 마이그레이션 전 설정은 복원되지 않으므로 명시적 동의 필요 |

현재 사용자용 앱을 처음 설치할 때만 폴더를 선택할 수 있습니다. **기존 설치를 찾았습니다** 화면이 나타나면 복구, 재설치, 업데이트, 다운그레이드 모두 기존 설치 폴더에서 진행합니다.

프로젝트의 **설정 유지**에서 보존할 파일과 레지스트리 값을 지정하세요. [유지 관리와 설정 마이그레이션](docs/maintenance.md)에 버전별 동작과 무인 실행 옵션을 정리했습니다.

![기존 설치의 복구와 재설치 선택](docs/repair.png)

저장소 루트에서 `.\examples\maintenance\build.ps1`을 실행하면 같은 키로 서명한 1.0.0과 2.0.0 데모 설치 파일을 만듭니다. 설정 변환과 롤백 동작을 직접 확인할 수 있습니다.

다음 예시는 사용자용 EXE의 설치, 검사, 복구와 제거를 수행합니다. 테스트에는 전용 빈 폴더를 사용하세요.

```powershell
$dir = Join-Path $env:LOCALAPPDATA 'Programs\Notes'
& $rsi install $build.output --silent --dir $dir --log .\install.jsonl
& $rsi audit $dir
& $rsi repair $build.output --silent --dir $dir
& $rsi uninstall $build.output --silent --dir $dir
```

## 앱에서 자동 업데이트 시작하기

앱에서 업데이트 파일을 내려받아 서명을 검증한 뒤 해당 형식의 명령 하나를 실행합니다.

```powershell
.\Notes-2.0.0-setup.exe --autoupdate
& $rsi install .\Notes-2.0.0-user.msi --autoupdate
```

기존 앱과 ID와 서명자가 같고 더 높은 버전일 때 마법사 없이 진행합니다. 새 파일이 준비되면 앱과 보조 프로세스에 종료를 요청합니다. 설정을 이전하고 설치를 완료한 뒤 새 앱을 한 번 실행합니다. **Studio → 프로젝트 → 자동 업데이트**에서 실행 파일과 인수, 공지, 종료 대기 시간을 설정하세요. 공지를 비워 두면 확인 창이 뜨지 않습니다.

[앱 연동 예제와 실패 처리](docs/autoupdate.md)에서 서명 검증, 정상 종료, 무인 실행과 로그를 확인할 수 있습니다.

## 배포와 검증

- **자체 서명**은 첫 빌드에서 프로젝트별 키를 `.rs-installer/signing.pfx.dpapi`에 생성하고 Windows 사용자 계정으로 보호합니다. 같은 프로젝트를 다시 빌드하면 키를 재사용합니다. 키 폴더를 공유하지 마세요.
- **공개 배포**에는 신뢰된 코드 서명 인증서와 타임스탬프를 사용합니다. [서명 설정](docs/signing.md)에 `RSI_SIGN_THUMBPRINT`, `RSI_TIMESTAMP_URL`, `--require-trusted` 사용법이 있습니다. 자체 서명만으로 Windows 신뢰나 SmartScreen 통과가 보장되지는 않습니다.
- **Studio 자체 설치 파일**은 저장소 루트에서 `.\examples\studio\build.ps1`로 한 쌍을 만듭니다. `examples\studio-msi`는 이전의 별도 제품 ID를 유지하는 네이티브 예제입니다. [서비스 예제](examples/windows-service/)는 모든 사용자용 EXE와 MSI를 만듭니다.
- **자동 테스트**는 `cargo test --locked`로 실행합니다. 테스트용 루프백 서버와 임시 키를 사용해 실제 서명, 파일 변조, 오프라인 Cargo 빌드, 설치 충돌, 복구와 제거를 점검합니다. UI 테스트는 Playwright와 Chromium을 준비한 후 `node ui/studio.test.cjs`로 실행합니다.

[프로젝트 형식과 CLI · JavaScript](docs/authoring.md) · [기능 조사와 구현 범위](docs/design.md) · [OTA 설정](docs/remote.md) · [MSI와 서비스](docs/msi.md) · [드라이버](docs/drivers.md) · [서명 운영](docs/signing.md)
