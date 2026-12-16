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

## 현재 범위

- Windows 10/11 x64에서 현재 사용자별 설치를 대상으로 합니다. 기본 경로는 `%LOCALAPPDATA%\Programs\<app.install_dir>`입니다. 관리자 권한 요청, 시스템 서비스·드라이버 등록, HKLM, 재부팅 시 교체, MSI 생성, 분할 미디어, 암호화된 설치 패키지, Inno Setup 스크립트 호환은 지원하지 않습니다.
- 설치 도중에 내려받을 주소와 해시는 서명된 패키지 안에 고정됩니다. 새 모듈 버전을 배포할 때는 프로젝트 버전과 해시를 갱신하고 새 설치 파일을 서명합니다. 백그라운드 자동 업데이트 서비스는 포함하지 않습니다.
- 같은 설치 경로에서는 설치·복구·제거 작업을 잠급니다. 기존 설치와 앱 ID 및 서명 인증서가 일치해야 업그레이드할 수 있습니다. 낮은 SemVer 버전은 차단합니다. 구성 요소를 바꾸려면 같은 경로를 지정해 `install`을 다시 실행합니다. 도구가 알지 못하는 파일과 충돌하면 실패합니다.
- 관리 대상은 `.rsi-receipt.json`으로 추적합니다. `audit`은 이 로컬 기록과 파일을 대조합니다. 영수증 자체의 위변조나 실행 파일의 안전성까지 보증하지 않습니다. 복구와 제거는 설치 당시와 SHA-256이 같은 원본 EXE를 사용합니다. 변경된 파일, 사용자가 추가한 파일과 변경된 레지스트리 값은 제거 시 남깁니다.
- Windows 앱 목록 등록을 사용하면 서명된 설치 파일 복사본을 `%LOCALAPPDATA%\RSInstaller\maintenance`에 둡니다. 실행 중인 복사본을 Windows가 잠근 경우 제거 후에도 캐시에 남을 수 있습니다. 다운로드 캐시는 별도로 유지합니다.
- 정상적으로 보고된 오류와 취소에 대해 롤백합니다. 정전·프로세스 강제 종료·디스크 장애에서 복구할 수 있는 영구 저널은 없습니다. 다운로드 캐시, 사용자 빌드 명령이 작업 폴더 밖에 만든 파일이나 변경한 시스템 설정은 롤백 대상에 포함되지 않습니다.
- 마법사 기본 문구는 한국어와 영어를 지원합니다. 편집기는 한국어입니다. 진단 로그와 외부 도구 오류에는 두 언어가 섞일 수 있습니다. WebView2를 설치하지 않은 환경에서는 무인 명령을 사용합니다.
