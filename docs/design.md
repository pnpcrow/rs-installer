# 설치 도구 조사와 구현 범위

## 설계에 반영한 기능

| 참고한 공식 자료 | 제품의 동작과 구현 선택 |
| --- | --- |
| [Inno Setup 기능 개요](https://jrsoftware.org/inno-setup/documentation/topic_whatisinnosetup.htm) | 단일 실행 파일, 구성 요소 선택, 압축, 단계형 화면, 레지스트리, 바로가기, 무인 설치·제거, 서명을 기본 작업 흐름에 넣었습니다. 이 프로젝트는 Pascal 대신 내장 Boa 엔진에서 동기식 JavaScript 훅을 실행합니다. |
| [Inno Setup DownloadTemporaryFile](https://jrsoftware.org/inno-setup/documentation/topic_isxfunc_downloadtemporaryfile.htm) | Inno Setup도 다운로드와 해시 확인을 지원합니다. RS Installer에서는 원격 모듈마다 해시를 필수로 받고, 선택·의존성 해결·캐시·오프라인 설치·소스 빌드를 하나의 선언형 프로젝트로 관리합니다. |
| [Qt Installer Framework 구성 요소와 유지 관리](https://doc.qt.io/qtinstallerframework/ifw-overview.html) | 선택한 모듈과 필수 의존성만 내려받습니다. 재설치로 구성 요소를 바꿀 수 있고 설치 기록을 바탕으로 복구하거나 제거합니다. |
| [Advanced Installer 필수 조건](https://www.advancedinstaller.com/user-guide/prerequisites.html) | 프로젝트에 필요한 도구와 최소 여유 공간을 선언해 설치 전에 점검합니다. 필요한 컴파일러나 SDK 자체를 자동으로 설치하지 않습니다. |
| [Windows Installer 롤백](https://learn.microsoft.com/en-us/windows/desktop/Msi/rollback-installation) | 설치 파일을 대상과 같은 볼륨에 준비하고 기존 관리 파일을 임시 보관합니다. 변경 도중 오류가 나면 파일 이동, 바로가기, 레지스트리 변경을 역순으로 되돌립니다. |
| [Windows SmartScreen 평판](https://learn.microsoft.com/en-us/windows/apps/package-and-deploy/smartscreen-reputation) | 서명 무결성과 게시자 신뢰를 구분해 표시합니다. 신뢰 저장소 변경 없이 개발 키를 사용하고, 정식 배포에서는 신뢰된 인증서와 타임스탬프를 지정합니다. |

## 0.2.0 확장 범위와 설계 근거

설치 대상은 Windows 10/11 x64입니다. 기존 프로젝트의 기본값은 사용자별 EXE입니다. 관리자 권한이 필요한 작업은 Windows Installer의 표준 테이블로 선언합니다. 이에 따라 임의의 JavaScript나 원격 빌드 명령에 시스템 권한을 줄 필요가 없습니다.

| 대상 | 적용 방식 | 적용 범위와 제약 |
| --- | --- | --- |
| MSI 생성 | Rust로 MSI 데이터베이스와 내장 CAB를 작성하고 [패키지 전체에 서명](https://learn.microsoft.com/en-us/windows/win32/msi/authoring-a-fully-verified-signed-installation) | 기존 CLI·Studio와 동일한 프로젝트. 로컬 모듈을 Feature와 Component로 변환. 외부 WiX 빌드 도구 없이 생성 |
| 관리자 권한·HKLM | [설치 범위](https://learn.microsoft.com/en-us/windows/win32/msi/installation-context)를 제작 시 고정하고 레지스트리·바로가기·설치 폴더를 함께 결정 | 모든 사용자용 MSI에서 Program Files와 HKLM 사용. 관리자 승인은 Windows 정책에 따름. 제작 도구는 일반 권한 유지 |
| 시스템 서비스 | [ServiceInstall](https://learn.microsoft.com/en-us/windows/win32/msi/serviceinstall-table)과 [ServiceControl](https://learn.microsoft.com/en-us/windows/win32/msi/servicecontrol-table)을 필수 실행 파일의 구성 요소에 연결 | x64 Win32 독립 프로세스. 서비스 계정은 LocalService와 NetworkService. 기존 이름·경로 충돌 검사. 계정 암호를 패키지에 저장하지 않음 |
| PnP 드라이버 | [DIFx 지원 종료 지침](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/difx-guidelines)과 [PnPUtil](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-command-syntax)에 따라 제조사 서명과 INF·CAT 연결을 확인하고 명시적으로 적용 | MSI에 파일 포함. 드라이버 저장소는 여러 장치나 제품이 공유할 수 있어 장치 변경과 앱 제거를 분리 |
| MSI 사용 중 파일·재부팅 | [Windows Installer와 Restart Manager](https://learn.microsoft.com/en-us/windows/win32/msi/using-windows-installer-with-restart-manager)의 기본 동작에 맡기고 CLI가 재시작 필요 여부를 반환 | 자동 재부팅 없음. EXE에는 재부팅 후 파일 교체 대기열이 없음 |
| EXE 앱 자동 업데이트 | [`--autoupdate`](autoupdate.md)에서 기존 설치 파일과 실행 프로세스를 대조하고 종료 후 설정 이전 및 재실행 | 동일 사용자·세션의 일반 권한 프로세스에 한정. 강제 종료는 제작자가 명시한 경우만 허용 |

실행 예제와 시험 절차는 [MSI와 서비스](msi.md), [드라이버](drivers.md), [서명 운영](signing.md)에 정리했습니다.

## 후속 설계가 필요한 기능

| 대상 | 적용 전에 결정할 사항 |
| --- | --- |
| 분할 미디어 | 대용량 오프라인 배포는 외부 CAB와 볼륨별 해시·서명, 매체 누락 시 이어받기 및 복구 원본 경로가 필요합니다. 현재는 내장 CAB 한 개를 지원합니다. |
| 암호화된 설치 파일 | 대상 사용자나 장치별 복호화 키의 발급·회수와 오프라인 사용 정책이 필요합니다. 패키지 서명은 내용의 기밀성을 제공하지 않습니다. |
| Inno Setup 가져오기 | 파일·바로가기·레지스트리는 선언형 매핑을 우선 검토합니다. 전처리기 조건과 Pascal Script는 변환 불가능한 위치를 보고하고 수동 검토하는 절차가 필요합니다. |
| 새 버전 검색과 배포 채널 | 앱이 새 버전을 찾고 설치 파일을 내려받아 검증한 뒤 자동 업데이트를 시작합니다. 공통 버전 검색 서비스와 배포 채널 관리는 포함하지 않습니다. |

## 0.8.0 공통 패키지

[형식과 설치 범위별 기능표](msi.md)에 현재 동작을 정리했습니다. 한 번의 빌드에서 서명된 마법사와 MSI를 만들고 EXE에서 같은 MSI를 사용합니다. 설치된 앱은 하나로 등록됩니다. 서비스와 드라이버는 두 형식 모두 Windows Installer의 표준 구성 요소를 사용합니다. JS, OTA, 소스 빌드는 일반 사용자 세션에서만 실행합니다.

## 사용자용 공통 엔진

- 기본 경로는 `%LOCALAPPDATA%\Programs\<app.install_dir>`입니다. 모든 사용자용 배포는 별도의 네이티브 구성 요소를 사용합니다.
- 설치 도중에 내려받을 주소와 해시는 서명된 패키지 안에 고정됩니다. 새 모듈 버전을 배포할 때는 프로젝트 버전과 해시를 갱신하고 새 설치 파일을 서명합니다. 백그라운드 자동 업데이트 서비스는 포함하지 않습니다.
- 같은 설치 경로에서는 작업을 잠그고 기존 앱 ID와 서명 인증서를 대조합니다. [유지 관리](maintenance.md)에서 SemVer 우선순위에 따라 가능한 작업을 정합니다. 같은 버전에서 모듈을 바꾸려면 `install --mode reinstall`을 사용합니다. 낮은 버전은 명시적 동의가 필요합니다.
- 관리 대상은 `.rsi-receipt.json`으로 추적합니다. `audit`은 이 로컬 기록과 파일을 대조합니다. 영수증 자체의 위변조나 실행 파일의 안전성까지 보증하지 않습니다. 제거 시 설치 당시와 같은 원본 EXE를 사용합니다. 사용자 설정, 변경된 파일, 추가한 파일과 변경된 레지스트리 값은 제거 시 남깁니다.
- 단독 EXE에서 Windows 앱 목록 등록을 사용하면 서명된 설치 파일 복사본을 `%LOCALAPPDATA%\RSInstaller\maintenance`에 둡니다. 실행 중인 복사본을 Windows가 잠근 경우 제거 후에도 캐시에 남을 수 있습니다. 동시 빌드에서는 Windows Installer의 제품 등록과 서명된 패키지 캐시를 사용합니다.
- 정상적으로 보고된 오류와 취소에 대해 롤백합니다. 정전·프로세스 강제 종료·디스크 장애에서 복구할 수 있는 영구 저널은 없습니다. 명시적으로 보관한 다운로드 캐시, 사용자 빌드 명령이 작업 폴더 밖에 만든 파일이나 변경한 시스템 설정은 롤백 대상에 포함되지 않습니다.
- [다국어 마법사](languages.md)는 한국어·영어 기본 문구와 프로젝트별 추가 번역을 설치 파일에 담습니다. 설치된 앱의 언어를 기억하고 Windows 표시 언어를 감지할 수 있습니다. 편집기는 한국어입니다. 진단 로그와 외부 도구 오류는 마법사와 다른 언어로 표시될 수 있습니다. WebView2를 설치하지 않은 환경에서는 무인 명령을 사용합니다.
