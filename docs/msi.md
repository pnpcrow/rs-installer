# MSI 제작과 Windows 서비스 배포

Windows 10/11 x64용입니다. Studio에서 **프로젝트 → 패키지 형식 → MSI**를 선택하세요. 일반 사용자용과 모든 사용자용을 각각 만들 수 있습니다. 기존 EXE 프로젝트는 설정을 바꾸기 전까지 현재 사용자용 EXE로 빌드됩니다.

| 선택 기준 | EXE | MSI |
| --- | --- | --- |
| 설치 화면 | 테마, 문구, 사용권 확인, 선택 단계 | Windows Installer 기본 진행 화면 또는 무인 실행 |
| 모듈 | 로컬, OTA, 설치 PC에서 소스 빌드 | 로컬 파일을 내장 CAB로 압축하고 모듈을 Feature에 연결 |
| 스크립트 | 사용자 권한의 JS 훅 | 실행하지 않음 |
| 설치 범위 | 현재 사용자 | 현재 사용자 또는 모든 사용자 |
| 레지스트리 | HKCU | 사용자용 HKCU, 모든 사용자용 HKLM |
| 시스템 서비스 | 지원하지 않음 | 모든 사용자용에서 Win32 독립 프로세스 서비스 등록 |
| 드라이버 | 지원하지 않음 | 모든 사용자용에서 패키지 배치 후 관리자가 별도로 적용 |
| 유지 관리 | 영수증과 원본 EXE | Windows Installer에서 제품과 구성 요소 관리 |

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

- `payload`의 README를 실제 파일로 바꾸고 제품마다 **고유한 앱 ID와 전용 설치 경로**를 사용하세요. CLI로 MSI 프로젝트를 만들 때 ID를 생략하면 임의 ID가 저장됩니다. EXE에서 전환할 때는 기본값 `my-app`을 변경하세요. 같은 경로에 EXE와 MSI를 함께 설치하면 두 관리자가 서로의 파일을 변경할 수 있습니다.
- [설치 범위](https://learn.microsoft.com/en-us/windows/win32/msi/installation-context)는 제작 시 지정합니다. `user`는 현재 사용자의 로컬 앱 데이터 아래 `Programs\<install_dir>`, `machine`은 64비트 Program Files 아래 `<install_dir>`를 사용합니다. 모든 사용자용을 무인 설치하려면 관리자 권한이 있는 배포 환경이 필요합니다. Studio에서 프로젝트를 제작하는 데는 관리자 권한이 필요하지 않습니다.
- 원격 모듈, 사용자 지정 도구 검사, 최소 여유 공간 설정, 사용권 동의 단계가 있으면 검증이 중단됩니다. Windows Installer 자체 디스크 공간 계산을 사용합니다. EXE의 테마와 단계는 프로젝트에 보존됩니다. 직접 작성한 JS가 있다면 명시적으로 `msi_ignore_script: true`를 설정해야 합니다. JS 내용은 MSI에 들어가지 않습니다.
- 한국어는 Windows-949, 영어는 Windows-1252를 사용합니다. 데이터베이스에서 표현할 수 없는 문자는 빌드 오류로 처리합니다. 내장 CAB 하나에 파일 32,767개까지, 압축 전 합계 2,000,000,000바이트 미만을 지원합니다.
- `registry`는 선택한 루트 아래 `Software\회사\제품` 경로의 문자열 값입니다. `{directory}`는 MSI에서 끝에 역슬래시가 붙습니다. `Software\RSInstaller`는 내부용입니다. `register_uninstaller: false`는 설치된 앱 목록에서 숨기며 Windows Installer의 제품 등록은 유지됩니다.

## 설치와 버전 관리

아래 명령은 실제로 사용자용 예제 제품을 설치하고 복구한 뒤 제거합니다. 예제 전용 폴더를 사용하세요. 배포 자동화에서는 [서명 정책](signing.md)에 따라 별도로 받은 인증서 지문과 `--require-trusted`를 적용합니다.

```powershell
$pin = $m.signature.certificate_sha256
& $rsi install $m.output --modules core --silent --certificate-sha256 $pin
if ($LASTEXITCODE -ne 0) { throw '설치 실패' }
& $rsi repair $m.output --silent --certificate-sha256 $pin
& $rsi uninstall $m.output --silent --certificate-sha256 $pin
```

- `install --modules core,guide`처럼 설치할 모듈을 명시하면 필수 모듈과 의존성을 포함합니다. 같은 버전에서 선택을 바꾸려면 `--mode reinstall`을 추가합니다. 생략하면 최초 설치 시 프로젝트 기본값을 사용하고 유지 관리 시 기존 선택을 이어받습니다. `--dir`, `--var`, `--language`, `--cache`, `--allow-build`는 MSI에서 지원하지 않습니다.
- 버전은 `major.minor.build`이며 최대 `255.255.65535`입니다. 앱 ID와 범위로 UpgradeCode를 정하고 버전까지 포함해 ProductCode를 만듭니다. 빌드마다 PackageCode가 달라집니다. 배포 파일을 변경했다면 버전을 올리세요. [Upgrade 테이블](https://learn.microsoft.com/en-us/windows/win32/msi/upgrade-table)과 [RemoveExistingProducts](https://learn.microsoft.com/en-us/windows/win32/msi/removeexistingproducts-action)를 사용합니다. 설정을 보호해야 할 때는 새 제품이 공유 구성 요소를 등록한 뒤 같은 트랜잭션 안에서 이전 제품을 제거합니다.
- `rsi install`은 기존 제품의 캐시된 MSI와 새 MSI의 서명자를 비교합니다. Windows Installer에서 MSI를 직접 열면 RS Installer의 작업 선택과 인증서 비교를 거치지 않습니다. 직접 실행의 기본 정책은 다운그레이드 차단입니다. 의도적인 [롤백 절차](maintenance.md)는 `rsi install`을 사용합니다.
- [REINSTALLMODE](https://learn.microsoft.com/en-us/windows/win32/msi/reinstallmode)의 `p`로 누락된 파일을 복구하고 `a`로 프로그램 파일을 다시 설치합니다. 유지할 설정에는 [NeverOverwrite](https://learn.microsoft.com/en-us/windows/win32/msi/component-table)를 적용합니다. 설정 파일은 선택 모듈을 해제해도 유지되도록 기본 구성 요소로 설치합니다. 명시적인 `uninstall`에서는 Windows Installer가 설정을 포함해 관리 파일을 삭제할 수 있습니다. 별도 보관할 사용자 데이터는 설치 경로 밖에 두세요. `audit`과 `prefetch`는 EXE 전용입니다.
- CLI는 `/norestart`를 지정합니다. Windows Installer가 3010 또는 1641을 반환하면 JSON에 원래 `exit_code`와 `reboot_required: true`가 표시됩니다. 운영 환경에서 재시작 일정을 별도로 관리하세요.

## Win32 서비스

![Studio 시스템 서비스 편집 화면](msi-service.png)

[서비스 예제](../examples/windows-service/)의 Rust 코드는 서비스 제어 관리자에 상태를 보고하고 중지 요청을 처리합니다. 다음 명령은 서비스 실행 파일과 MSI를 만들고 계획을 출력합니다. 서비스 등록은 MSI 설치 시 진행됩니다.

```powershell
.\examples\windows-service\build.ps1
& .\target\release\rsi.exe plan .\examples\windows-service
```

`package_format`은 `msi`, `scope`는 `machine`으로 지정합니다. `services`의 각 항목은 다음과 같습니다.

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
