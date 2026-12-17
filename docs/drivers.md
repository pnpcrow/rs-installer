# Windows PnP 드라이버 패키지

대상은 **제조사가 서명한 Windows x64 PnP 드라이버**입니다. 운영체제에서 INF와 카탈로그를 검증하고 드라이버 순위를 판단할 수 있어야 합니다. Windows 10 버전 1607부터 지원하는 [PnPUtil](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-command-syntax)을 사용합니다. [DIFx 지원 종료 지침](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/difx-guidelines)에 따라 기존 DIFxApp MSI 작업에 의존하지 않습니다.

Windows Installer의 [ServiceInstall 테이블](https://learn.microsoft.com/en-us/windows/win32/msi/serviceinstall-table)은 커널 드라이버와 파일 시스템 드라이버를 지원하지 않습니다. 앱의 Win32 서비스는 `services`에, 제조사 PnP 패키지는 `drivers`에 등록하세요. 임의의 SYS 파일을 서비스로 등록하거나 프로젝트 서명키로 드라이버를 다시 서명하는 기능은 제공하지 않습니다.

## 프로젝트 구성

EXE와 MSI 모두 **모든 사용자**(`scope: "machine"`) 범위에서 드라이버 패키지를 배포합니다. Studio에서 **프로젝트 → 패키지 형식 → 설치 범위**를 변경하고 **PnP 드라이버 → 드라이버 추가**를 선택하세요. 두 형식 모두 Windows Installer가 파일을 관리합니다.

아래 `installer.json` 예시의 `package_format`은 기본 출력 형식입니다. `exe`로 설정해도 됩니다. SHA-256 값은 제조사에서 받은 실제 CAT 파일의 전체 해시로 교체하세요.

```json
{
  "package_format": "msi",
  "scope": "machine",
  "drivers": [
    {
      "id": "sensor",
      "inf": "vendor/sensor/device.inf",
      "catalog": "vendor/sensor/device.cat",
      "sha256": "<실제 CAT 파일의 SHA-256을 64자리 16진수로 입력>",
      "install": false
    }
  ]
}
```

- 제조사가 배포한 INF, CAT, SYS, DLL 및 필요한 하위 폴더를 전용 폴더에 함께 넣습니다. 예시에서는 `vendor/sensor` 전체가 패키지에 포함되어 설치 폴더의 `Drivers/sensor`에 배치됩니다. 테스트 파일이나 비밀값을 이 폴더에 두지 마세요.
- INF와 CAT는 같은 폴더에 있어야 합니다. Windows가 현재 플랫폼에서 선택하는 카탈로그를 지정합니다. 프로젝트 최상위, `dist`, 절대 경로, 상위 경로, 정션과 심볼릭 링크를 사용할 수 없습니다.
- `rsi hash .\MyProject\vendor\sensor\device.cat`으로 해시를 계산하고 신뢰할 수 있는 제조사 자료와 대조합니다. 새 드라이버 버전을 배포할 때는 폴더를 새 패키지로 교체하고 해시와 앱 버전을 갱신한 뒤 `rsi build .\MyProject --both`로 두 설치 파일을 다시 빌드하세요.

## 검토와 적용

앱 설치와 [Windows 드라이버 저장소에 패키지 추가](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/driver-store)는 별개 작업입니다. 설치 마법사는 드라이버 파일을 배포합니다. 장치 변경은 관리자가 특정 드라이버 ID를 지정해 별도로 승인합니다.

```powershell
# 제작 PC에서 패키지 한 개의 검증 결과와 실행 계획 확인
rsi driver .\MyProject sensor

# 대상 PC에서 설치된 버전과 일치하는 EXE 또는 MSI 중 하나 선택
$setup = '.\MyApp-setup.exe'  # 또는 '.\MyApp.msi'
rsi driver $setup sensor --require-trusted

# 계획과 서명자를 확인하고 관리자 권한의 세션에서 실행
rsi driver $setup sensor --require-trusted --apply
```

`--require-trusted`는 지정한 EXE 또는 MSI 서명의 Windows 신뢰 체인을 검사합니다. 자체 서명 설치 파일로 시험한다면 신뢰된 경로로 받은 배포 인증서 지문을 `--certificate-sha256`으로 지정할 수 있습니다. 드라이버 카탈로그는 두 경우 모두 Windows에서 신뢰해야 합니다. 프로젝트 폴더를 입력하면 프로젝트 자체에는 설치 파일 서명 검사가 적용되지 않습니다. 관리자 권한으로 사용할 때는 출처를 확인하고 일반 사용자가 변경할 수 없는 경로를 선택하세요.

`--apply`를 생략하면 `applied: false`와 함께 서명자, 카탈로그 해시, 실행 파일과 인수, 현재 권한 상태를 JSON으로 출력합니다. `--apply`가 있어도 일반 권한 세션에서는 중단하며 권한 상승 창을 띄우지 않습니다. 한 번에 INF 한 개만 처리합니다.

| 설정 | 관리자 승인 후 동작 |
| --- | --- |
| `install: false` (기본값) | `/add-driver`로 드라이버 저장소에 추가합니다. 이후 장치를 연결하면 Windows에서 선택할 수 있습니다. |
| `install: true` | `/install`도 지정해 **일치하는 모든 장치**에 설치나 업데이트를 요청합니다. 기존 드라이버보다 순위가 낮은 패키지로 강제 교체하지 않습니다. |

카탈로그 해시와 [WinVerifyTrust의 신뢰 판정](https://learn.microsoft.com/en-us/windows/win32/api/wintrust/nf-wintrust-winverifytrust)을 확인한 후, [SetupVerifyInfFileW](https://learn.microsoft.com/en-us/windows/win32/api/setupapi/nf-setupapi-setupverifyinffilew)로 INF의 서명과 실제 선택된 CAT 경로를 대조합니다. 카탈로그 신뢰 판정은 로컬 캐시를 사용합니다. 사전 검증만으로 모든 파일의 존재나 장치 호환성이 보장되지는 않습니다. 저장소 추가 시 Windows가 INF에서 참조하는 파일과 설치 정책을 최종 확인합니다.

## 반환값과 유지 관리

[PnPUtil 종료 코드](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-return-values) 0은 성공입니다. 3010은 성공했지만 재부팅이 필요해 JSON의 `reboot_required`가 `true`가 됩니다. 도구가 재부팅을 실행하지 않습니다. 259는 장치가 일치하지 않거나 더 나은 드라이버가 이미 설치된 경우입니다. 이 경우 도구가 실패를 보고하더라도 저장소에는 패키지가 남을 수 있습니다. `%windir%\inf\setupapi.dev.log`와 `pnputil /enum-drivers`를 확인하세요.

여러 장치와 앱이 패키지를 공유할 수 있으므로 앱 제거와 이전 버전으로의 롤백은 드라이버 저장소에서 패키지를 삭제하지 않습니다. 드라이버 제거는 관리자가 장치와 설치된 OEM INF의 관계를 확인한 뒤 Windows의 장치 관리 절차에 따라 별도로 수행합니다.
