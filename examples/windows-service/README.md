# Windows 서비스용 EXE와 MSI 예제

`RsiExampleService`는 [Windows 서비스 진입점](https://learn.microsoft.com/en-us/windows/win32/services/writing-a-servicemain-function)을 구현한 독립 Rust 프로그램입니다. [windows-service](https://docs.rs/windows-service/0.8.1/windows_service/)를 통해 서비스 제어 관리자에 실행 상태를 보고하고, 중지 또는 시스템 종료 요청이 올 때까지 대기합니다. 네트워크 통신이나 파일 쓰기는 하지 않습니다.

## 빌드

Windows x64에서 저장소 루트를 열고 PowerShell로 실행하세요. 도구와 서비스 예제를 빌드하고 서명된 EXE와 MSI를 함께 만듭니다. 이 명령은 서비스를 등록하거나 시작하지 않습니다.

```powershell
.\examples\windows-service\build.ps1
```

기존에 빌드한 CLI를 사용하려면 `-RsiPath .\target\debug\rsi.exe`를 추가하세요. 결과물은 이 예제의 `dist\dev.pnpcrow.rsi-service-example-1.0.0-machine.msi`와 `dist\dev.pnpcrow.rsi-service-example-1.0.0-setup.exe`입니다. [서명 설정](../../docs/signing.md)에 따라 개발 키 또는 배포 인증서를 사용합니다.

## 설정 확인

- `installer.json`의 필수 로컬 모듈이 `payload/rsi-service-example.exe`를 설치 폴더의 `bin/rsi-service-example.exe`로 배치합니다. 서비스의 `path`는 이 **설치 후 경로**와 일치해야 합니다.
- `services[0].name`과 `src/main.rs`의 `NAME`을 동일하게 유지하세요. 이 예제는 `LocalService` 계정에서 수동으로 시작하며 설치 중에는 시작하지 않습니다.
- 실제 설치는 관리자 권한을 요구하며 모든 사용자를 대상으로 서비스를 등록합니다. 기동·중지·제거 검증에는 별도 테스트 VM을 권장합니다.
