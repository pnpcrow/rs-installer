# MSI 제작과 Windows 서비스 배포

Windows 10/11 x64용입니다. Studio에서 **프로젝트 → 패키지 형식 → EXE와 MSI 함께 빌드**가 기본으로 선택됩니다. CLI는 `rsi build .\notes --both`를 사용합니다. 두 결과물 중 하나만 실행하면 됩니다. 함께 생성한 EXE에는 배포용 MSI와 동일한 서명된 데이터베이스가 들어 있습니다. 두 형식은 같은 제품과 버전으로 등록됩니다.

![두 형식을 함께 만드는 Studio 프로젝트 설정](paired-build.png)

| 기능 | EXE와 MSI의 동작 | 조건 |
| --- | --- | --- |
| 설치 마법사 | 테마, 배경, 아이콘, 고정 크기, 크롬리스 창, 단계별 문구, EULA, 구성 요소 선택 | 대화형 실행 시 WebView2 필요 |
| [다국어 설치](languages.md) | 한 파일에 번역 내장, Windows 표시 언어 감지, 첫 화면에서 언어 선택 및 저장 | 마법사 표시 언어를 바꿔도 MSI의 `ProductLanguage`는 프로젝트 기본 언어 유지 |
| [바탕화면 실행 아이콘](authoring.md#바탕화면-실행-아이콘) | 설치 완료 화면에서 기본 체크, 선택 해제 가능 | 실행 대상 EXE가 있을 때 표시. 시작 메뉴와 별도 관리 |
| 설치 범위 | 사용자별 HKCU 또는 모든 사용자용 HKLM | 제작 시 고정. 사용자용은 최초 설치 폴더 선택 가능 |
| [레지스트리 충돌 처리](maintenance.md#레지스트리-값이-이미-있는-경우) | 동일한 기존 값을 다시 쓰지 않고 앱 제거 시에도 보호 | 사용자용 공통 엔진에 적용. 네이티브 구성 요소는 Windows Installer가 관리 |
| 유지 관리 | 설치, 리페어, 재설치, 업데이트, 경고 후 다운그레이드 | 제품 ID, 범위, 배포 서명자와 파일 관리 방식 유지 |
| [다른 설치 도구에서 전환](migration.md) | 지정 파일 정리, 등록된 EXE 실행, MSI 제품 제거 | 현재 사용자용 공통 엔진. 마법사에서 동의하거나 `rsi install`에 `--silent --accept-migration` 지정 |
| JS·설정 이전·OTA·소스 빌드 | 사용자용 공통 엔진에서 동일한 스크립트와 설치 결과 기록 사용 | 일반 사용자 세션에서 실행. 소스 빌드 동의 필요 |
| [HTTPS 인증서 검증](remote.md#https-인증서-내장) | 기본은 시스템 인증서 저장소 사용. 모듈별로 서버 인증서 또는 CA를 두 패키지에 내장 가능 | OTA 파일과 소스 ZIP 다운로드에 적용. 파일 SHA-256도 필수 |
| 앱 자동 업데이트 | 먼저 파일을 준비한 다음 기존 앱 종료, 업데이트, 재실행 | 사용자용 공통 엔진. EXE는 `--autoupdate`, MSI는 `rsi install 파일.msi --autoupdate` |
| 서비스·드라이버 | 동일한 Windows Installer 구성 요소로 배포 | 모든 사용자용 로컬 모듈. 서명된 드라이버의 적용은 관리자 별도 실행 |
| 형식별 실행 방식 | EXE는 자체 CLI 인수와 독립적인 사용자용 단일 빌드, MSI는 네이티브 `msiexec` 인수와 배포 도구 통합 | EXE와 MSI를 함께 빌드할 때는 MSI 버전과 데이터베이스 제한이 양쪽에 적용됨 |

## 파일 관리 방식

- **사용자용 공통 엔진**은 EXE를 기본 형식으로 두고 함께 빌드하거나, MSI 프로젝트에 JS, 원격 모듈, 이전 설치 전환, 앱 자동 업데이트 설정, 도구·공간 검사를 넣을 때 사용합니다. `rsi verify 파일.msi`에서 `managed`가 `true`입니다. 공통 엔진이 파일, 설정, 바로가기와 레지스트리를 처리하고 Windows Installer가 제품·모듈 선택과 제거 항목을 등록합니다. 모듈 출처에 관계없이 최종 파일로 복구와 업데이트를 판단합니다. 임시 다운로드와 빌드 작업 폴더는 준비 완료, 오류, 취소 시 정리합니다.
- **네이티브 구성 요소**는 기존의 로컬 파일 전용 MSI 프로젝트와 모든 사용자용 패키지에서 사용합니다. Windows Installer가 CAB 파일, 구성 요소, 레지스트리와 서비스를 직접 관리합니다. 모든 사용자용은 고정된 Program Files 경로를 사용합니다. 사용자 정의 JS와 원격 빌드를 관리자로 실행하지 않습니다. 사용자 정의 훅을 명시적으로 제외하려면 `msi_ignore_script`를 켭니다. 동시 빌드에서는 양쪽에 적용됩니다.
- 같은 제품을 계속 배포할 때 관리 방식이 바뀌면 기존 제품을 자동으로 인수하지 않습니다. 기존 단독 사용자용 EXE에서 공통 엔진으로 업데이트하는 경우에는 설정과 등록을 이어받습니다. 형식을 번갈아 배포하려면 매번 `--both`로 두 파일을 함께 만드세요.

MSI를 열면 [InstallUISequence](https://learn.microsoft.com/en-us/windows/win32/msi/installuisequence-table)에서 [서명한 마법사](https://learn.microsoft.com/en-us/windows/win32/msi/custom-action-type-2)를 실행합니다. 실제 등록은 마법사에서 요청한 한 번의 무인 실행으로 처리합니다. 취소 시 설치하지 않습니다. 원본 패키지, 마법사, EXE의 서명자와 앱 정보를 대조합니다.

## 프로젝트 만들기

PowerShell 7에서 저장소 루트를 열고 다음 명령을 실행합니다. 설치하지 않고 프로젝트를 생성하고 검증해 서명된 MSI를 만들 수 있습니다.

```powershell
$rsi = (Resolve-Path .\target\release\rsi.exe).Path
& $rsi init .\notes-msi --id dev.example.notes --name 'Notes' --package-format msi --scope user
'{"app":{"publisher":"Example","version":"1.0.0"}}' | & $rsi apply .\notes-msi
& $rsi validate .\notes-msi
& $rsi plan .\notes-msi
$m = & $rsi --json build .\notes-msi | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw 'MSI 빌드 실패' }
& $rsi verify $m.output --certificate-sha256 $m.signature.certificate_sha256
```

- `payload`의 README를 실제 파일로 바꾸고 제품마다 **고유한 앱 ID와 전용 설치 경로**를 사용하세요. CLI로 MSI 프로젝트를 만들 때 ID를 생략하면 임의 ID가 저장됩니다. EXE에서 전환할 때는 기본값 `my-app`을 변경하세요. 독립된 다른 제품과 설치 경로를 공유하지 마세요.
- [설치 범위](https://learn.microsoft.com/en-us/windows/win32/msi/installation-context)는 제작 시 지정합니다. `user`는 현재 사용자의 로컬 앱 데이터 아래 `Programs\<install_dir>`, `machine`은 64비트 Program Files 아래 `<install_dir>`를 사용합니다. 모든 사용자용을 무인 설치하려면 관리자 권한이 있는 배포 환경이 필요합니다. Studio에서 프로젝트를 제작하는 데는 관리자 권한이 필요하지 않습니다.
- 사용자용 공통 엔진은 사용자 정의 요구 사항과 빌드 동의를 검사합니다. 네이티브 구성 요소는 Windows Installer의 디스크 공간 계산을 사용합니다. 추가 요구 사항은 마법사와 CLI에서 확인하므로 해당 검사가 필요한 배포는 `rsi install`로 실행하세요.
- 한국어는 Windows-949, 영어는 Windows-1252를 사용합니다. 데이터베이스에서 표현할 수 없는 문자는 빌드 오류로 처리합니다. 네이티브 구성 요소의 내장 CAB 하나에 파일 32,767개까지, 압축 전 합계 2,000,000,000바이트 미만을 지원합니다.
- `registry`는 선택한 루트 아래 `Software\회사\제품` 경로의 문자열 값입니다. `{directory}`는 네이티브 구성 요소에서 끝에 역슬래시가 붙습니다. `Software\RSInstaller`는 내부용입니다. `register_uninstaller: false`는 설치된 앱 목록에서 숨기며 Windows Installer의 제품 등록은 유지됩니다.

## 설치와 버전 관리

아래 명령은 실제로 사용자용 예제 제품을 설치하고 복구한 뒤 제거합니다. 예제 전용 폴더를 사용하세요. 배포 자동화에서는 [서명 정책](signing.md)에 따라 별도로 받은 인증서 지문과 `--require-trusted`를 적용합니다.

```powershell
$pin = $m.signature.certificate_sha256
& $rsi install $m.output --modules core --silent --certificate-sha256 $pin
if ($LASTEXITCODE -ne 0) { throw '설치 실패' }
& $rsi repair $m.output --silent --certificate-sha256 $pin
& $rsi uninstall $m.output --silent --certificate-sha256 $pin
```

- `install --modules core,guide`처럼 설치할 모듈을 명시하면 필수 모듈과 의존성을 포함합니다. 같은 버전에서 선택을 바꾸려면 `--mode reinstall`을 추가합니다. 생략하면 최초 설치 시 프로젝트 기본값을 사용하고 유지 관리 시 기존 선택을 이어받습니다.
- 현재 사용자용 앱을 처음 설치할 때 `--dir`로 폴더를 지정할 수 있습니다. [유지 관리](maintenance.md)에서는 Windows Installer에 등록된 폴더를 그대로 사용합니다.
- `rsi install 파일.msi --language en`으로 [마법사 언어](languages.md)를 지정하면 영어로 고정되고 드롭다운이 표시되지 않습니다. 공통 엔진은 `--var`, `--cache`, `--allow-build`도 받습니다.
- 버전은 `major.minor.build`이며 최대 `255.255.65535`입니다. 앱 ID와 범위로 UpgradeCode를 정하고 버전까지 포함해 ProductCode를 만듭니다. 빌드마다 PackageCode가 달라집니다. 배포 파일을 변경했다면 버전을 올리세요. [Upgrade 테이블](https://learn.microsoft.com/en-us/windows/win32/msi/upgrade-table)과 [RemoveExistingProducts](https://learn.microsoft.com/en-us/windows/win32/msi/removeexistingproducts-action)를 사용합니다. 네이티브 구성 요소에서 설정을 보호해야 할 때는 새 제품이 공유 구성 요소를 등록한 뒤 같은 트랜잭션 안에서 이전 제품을 제거합니다.
- 마법사와 `rsi install`은 이전 제품의 캐시된 MSI와 새 MSI의 서명자를 비교합니다. [다운그레이드](maintenance.md)는 마법사 또는 `rsi install 파일.msi --silent --mode rollback --accept-rollback`으로 실행합니다. 기존 설정을 유지하며 마이그레이션 이전 값은 복원하지 않습니다.
- [REINSTALLMODE](https://learn.microsoft.com/en-us/windows/win32/msi/reinstallmode)의 `p`로 네이티브 구성 요소의 누락된 파일을 복구하고 `a`로 프로그램 파일을 다시 설치합니다. 유지할 설정에는 [NeverOverwrite](https://learn.microsoft.com/en-us/windows/win32/msi/component-table)를 적용합니다. 설정 파일은 선택 모듈을 해제해도 유지되도록 기본 구성 요소로 설치합니다. 명시적인 `uninstall`에서는 Windows Installer가 설정을 포함해 관리 파일을 삭제할 수 있습니다. 별도 보관할 사용자 데이터는 설치 경로 밖에 두세요. 공통 엔진은 `audit`과 `prefetch`를 지원합니다.
- CLI는 `/norestart`를 지정합니다. Windows Installer가 3010 또는 1641을 반환하면 JSON에 원래 `exit_code`와 `reboot_required: true`가 표시됩니다. 운영 환경에서 재시작 일정을 별도로 관리하세요. 공통 엔진에서는 이 정보가 `msi` 객체에 들어 있습니다.

### 무인 배포

`rsi install 파일.msi --silent`를 권장합니다. 약관이 있으면 `--accept-license`, 선택한 소스 빌드가 있으면 `--allow-build`가 필요합니다. 자동 업데이트는 [약관 변경 여부](eula.md)를 확인합니다.

배포 도구에서 `msiexec /i 파일.msi /qn /norestart`를 사용하면 마법사를 건너뜁니다. 사전 승인한 경우에 한해 `RSI_ACCEPT_LICENSE=1`과 `RSI_ALLOW_BUILD=1`을 전달할 수 있습니다. 공통 엔진의 무인 설치도 일반 사용자 세션에서 실행해야 합니다. Windows Installer의 작업 순서 안에서 파일을 먼저 반영하므로 그 이후 제품 등록이 실패하면 파일 변경이 남을 수 있습니다. 마법사와 CLI는 등록에 실패하면 파일과 레지스트리 변경을 되돌립니다. `--autoupdate`, 변수, 오프라인 캐시와 명시적인 다운그레이드는 CLI를 사용합니다.

## Win32 서비스

![Studio 시스템 서비스 편집 화면](msi-service.png)

[서비스 예제](../examples/windows-service/)의 Rust 코드는 서비스 제어 관리자에 상태를 보고하고 중지 요청을 처리합니다. 다음 명령은 서비스 실행 파일과 두 설치 파일을 만들고 계획을 출력합니다. 서비스 등록은 설치 시 진행됩니다.

```powershell
.\examples\windows-service\build.ps1
& .\target\release\rsi.exe plan .\examples\windows-service
```

두 형식 모두 `scope`를 `machine`으로 지정합니다. `services`의 각 항목은 다음과 같습니다.

```json
{
  "name": "RsiExampleService",
  "display_name": "RS Installer Example Service",
  "description": "중지 요청을 기다리는 예제 서비스",
  "path": "bin/rsi-service-example.exe",
  "account": "local_service",
  "start": "manual",
  "start_on_install": false
}
```

- `path`는 필수 로컬 모듈이 배치하는 **설치 후 상대 경로**입니다. x64 EXE인지 검사하지만 프로그램이 실제 서비스 프로토콜을 구현하는지는 실행 시험이 필요합니다. 전용 경로를 사용하고 일반 사용자가 서비스 실행 파일이나 DLL을 바꿀 수 없도록 접근 권한을 확인하세요.
- [ServiceInstall](https://learn.microsoft.com/en-us/windows/win32/msi/serviceinstall-table)과 [ServiceControl](https://learn.microsoft.com/en-us/windows/win32/msi/servicecontrol-table) 표준 동작을 사용합니다. `local_service`와 `network_service`를 지원합니다. 시작 유형은 `manual`, `auto`, `disabled`입니다. 부팅 시 자동 시작과 설치 직후 시작은 별도 설정입니다. 비활성화한 서비스를 즉시 시작하도록 지정하면 거부합니다. 교체·제거 시 중지를 요청하고 제거 시 등록을 삭제합니다.
- [AppSearch](https://learn.microsoft.com/en-us/windows/win32/msi/appsearch-table)와 [RegLocator](https://learn.microsoft.com/en-us/windows/win32/msi/reglocator-table)로 기존 서비스의 유형, 실행 경로, 제품 소유 기록을 조회합니다. 다른 서비스와 이름이 겹치거나 기존 실행 경로가 바뀌면 작업이 차단될 수 있습니다. 이는 실수로 인한 충돌을 줄이기 위한 검사입니다. 실제 서비스 변경 권한은 Windows가 관리합니다.
- 드라이버는 [PnP 전용 절차](drivers.md)를 사용합니다. 앱을 제거해도 Windows 드라이버 저장소에서 패키지를 자동 삭제하지 않습니다.

## 검증 방법

`cargo test --locked`는 서비스 등록 없이 Windows Installer 세션에서 검색과 조건식을 검사합니다. `cargo test --locked --test msi_lifecycle -- --ignored`는 일반 사용자로 임시 제품을 실제로 설치해 모듈 선택·복구·버전 변경·제거를 확인합니다. 관리자 VM에서는 서비스 예제를 설치한 뒤 계정과 실행 경로, 수동 시작·중지, 복구, 상위 버전 교체, 제거 후 등록 해제를 순서대로 검사하세요. 드라이버는 해당 제조사의 지원 장치가 있는 격리 환경에서 별도로 시험하세요.
