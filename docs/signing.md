# Windows 설치 파일 서명

빌드 과정에서 앱 파일과 프로젝트 정보를 EXE 또는 MSI에 넣은 뒤 Authenticode SHA-256 서명을 추가합니다. 서명된 파일을 다시 열어 검증하고 성공한 파일만 배포 경로에 저장합니다. `--both`를 사용하면 마법사, 이를 포함한 MSI, 같은 MSI를 담은 EXE 순서로 서명합니다. 세 서명의 인증서 지문이 일치해야 합니다.

## 로컬 테스트

별도 설정 없이 Windows PowerShell 5.1과 .NET Framework 4.8이 있는 Windows에서 빌드합니다. 처음 빌드하면 프로젝트의 `.rs-installer/signing.pfx.dpapi`에 RSA 3072비트 개인키와 코드 서명용 자체 서명 인증서를 함께 저장합니다. 인증서 유효기간은 2년입니다. Windows의 신뢰 저장소를 변경하지 않습니다.

- 개인키는 [Windows DPAPI](https://learn.microsoft.com/en-us/windows/win32/api/dpapi/nf-dpapi-cryptprotectdata)의 현재 사용자 범위로 암호화됩니다. 일반적으로 같은 PC의 같은 Windows 사용자만 다시 사용할 수 있습니다. 해당 사용자 권한으로 실행되는 다른 프로그램도 키를 사용할 수 있습니다.
- `.rs-installer/`를 커밋하거나 배포하지 마세요. 키는 서명 시 메모리에서 불러오며 명령행에 전달하지 않습니다.
- 손상되거나 만료된 키가 있으면 빌드가 중단됩니다. 교체하려면 보관할 키를 프로젝트 외부의 안전한 위치로 옮긴 뒤 다시 빌드하세요. EXE와 `rsi install`로 관리하는 MSI는 기존 설치와 인증서 지문이 다르면 작업을 중단합니다. 교체 전 설정 백업, 기존 버전의 제거와 새 버전의 설치 절차를 준비하세요.

자체 서명은 파일 변경을 확인할 수 있지만 배포자 신원을 보증하지 않습니다. Windows에서 신뢰하지 않는 인증서는 검증 결과에 `trusted: false`로 표시됩니다. 테스트 배포 시에는 신뢰할 수 있는 별도 경로로 받은 인증서 지문과 `certificate_sha256`을 대조하세요.

## MSI 서명과 배포

같은 프로젝트에서 EXE와 MSI를 빌드하면 기존 키를 공유합니다. 새 MSI 프로젝트의 기본 명령은 다음과 같습니다.

```powershell
rsi init .\demo --id my-app --package-format msi --scope user
rsi build .\demo
rsi verify .\demo\dist\my-app-1.0.0-user.msi
```

- 설치 데이터베이스와 파일을 압축한 CAB를 [한 MSI 안에 담아 서명](https://learn.microsoft.com/en-us/windows/win32/msi/authoring-a-fully-verified-signed-installation)합니다. EXE에는 PE 인증서 테이블을 사용하고 MSI에는 Windows Installer의 서명 스트림을 사용합니다.
- 서명 후 MSI 테이블이나 포함된 파일을 바꾸면 검증이 실패합니다. [관리자 설치 이미지 생성](https://learn.microsoft.com/en-us/windows/win32/msi/digital-signatures-and-windows-installer)도 원본 MSI의 서명을 제거합니다. 최종 배포본을 기준으로 검증하세요.
- Windows Installer를 직접 실행하면 `rsi verify`의 인증서 지문 검사가 자동으로 적용되지 않습니다. 배포 자동화에서는 설치 전에 `rsi verify <패키지.msi> --require-trusted --certificate-sha256 <예상 지문>`을 실행하고 검증에 실패하면 중단하세요.
- MSI의 코드 서명은 개별 드라이버 패키지의 서명이나 관리자 승인을 대신하지 않습니다. 드라이버 카탈로그와 Windows 드라이버 서명 정책은 별도로 적용됩니다.

## 정식 배포

빌드 계정의 Windows 개인 인증서 저장소(`CurrentUser\My`)에서 사용할 수 있는 신뢰된 코드 서명 인증서와 Windows SDK의 [SignTool](https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool)이 필요합니다. PowerShell에서 다음 두 환경 변수를 설정하고 같은 세션에서 CLI 또는 Studio를 실행하세요.

```powershell
Get-ChildItem Cert:\CurrentUser\My -CodeSigningCert |
    Select-Object Subject, Thumbprint, NotAfter, HasPrivateKey

$env:RSI_SIGN_THUMBPRINT = '<인증서의 40자리 16진수 Thumbprint>'
$env:RSI_TIMESTAMP_URL = '<인증서 공급자가 안내한 RFC 3161 타임스탬프 서버 URL>'
```

SDK가 기본 위치에 없으면 `RSI_SIGNTOOL`에 신뢰할 수 있는 `signtool.exe`의 절대 경로를 지정합니다. 타임스탬프 URL은 SignTool 명령행에 전달되므로 로그인 정보나 쿼리 문자열이 없는 공개 HTTP(S) 엔드포인트를 사용하세요. 인증서 선택에는 Windows의 SHA-1 Thumbprint를 사용하고 파일 서명과 타임스탬프에는 SHA-256을 사용합니다.

두 변수 중 하나만 설정되거나 SignTool이 경고를 반환하거나 인증서 체인 또는 타임스탬프 확인에 실패하면 빌드가 중단됩니다. 로컬 키로 자동 전환하지 않습니다. 정식 배포 환경에서는 두 변수가 설정되었는지 사전에 확인하고 검증 결과의 `trusted`, `timestamped` 및 예상 인증서 지문을 모두 확인하세요. SDK를 사용하면 별도로 `signtool verify /pa /v /tw <설치파일.exe>`를 실행할 수도 있습니다.

## 검증의 범위

신뢰 가능한 별도 경로로 받은 배포자 인증서의 SHA-256 지문을 사용해 검증할 수 있습니다. 정식 배포용 예시는 다음과 같습니다.

```powershell
$pin = '<인증서 DER 바이트의 64자리 SHA-256 지문>'
rsi verify .\dist\my-app-1.0.0-setup.exe --require-trusted --certificate-sha256 $pin
if ($LASTEXITCODE -ne 0) { throw '배포자 검증 실패' }
```

로컬 자체 서명 패키지의 지문만 확인하려면 `--require-trusted`를 생략합니다. 신뢰할 수 없는 설치 파일은 실행 전에 이미 신뢰한 `rsi.exe`로 검사하세요.

설치 파일의 내장 서명은 [WinVerifyTrust](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust)로 검사합니다. 설치 파일을 오프라인으로 사용할 수 있도록 검증 시 로컬 인증서 체인과 캐시를 사용하며 인증서 폐기 여부를 온라인으로 조회하지 않습니다(`revocation_checked: false`). 로컬 테스트를 위해 신뢰되지 않은 자체 서명 인증서를 허용합니다. 서명이 없거나 서명된 내용이 변경된 경우에는 중단됩니다.

Authenticode는 [PE 형식의 일부 필드](https://learn.microsoft.com/en-us/windows/win32/debug/pe-format#appendix-a-calculating-authenticode-pe-image-hash)를 해시에서 제외합니다. 파일 전체를 비교하려면 빌드 결과의 `sha256`을 안전한 경로로 별도 공유하고 `Get-FileHash -Algorithm SHA256`으로 비교하세요. 서명 뒤에 인증서 테이블을 넘어선 데이터를 추가하면 이 도구가 패키지를 거부합니다.

**서명은 Windows 보안 검사를 통과한다는 보장이 아닙니다.** [Microsoft Defender SmartScreen](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation)은 파일과 배포자의 평판도 확인합니다. 공개 배포 전에 설치할 실행 파일, 다운로드 모듈, 소스 빌드 과정과 최종 설치 파일을 함께 검토하세요.
