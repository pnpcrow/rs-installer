# 앱에서 시작하는 자동 업데이트

앱에서 업데이트 파일을 받은 뒤 서명을 확인하고 아래 두 명령 중 하나를 사용합니다. EXE는 자체 실행 인수를, MSI는 별도로 실행할 수 있는 `rsi.exe`의 `install` 명령을 사용합니다. Studio에서 사용자용 프로젝트에 재실행할 앱을 지정한 뒤 두 형식을 함께 빌드하면 같은 자동 업데이트 정책이 적용됩니다. 업데이트 서버 확인과 패키지 다운로드는 앱에서 담당합니다.

```powershell
.\Notes-2.0.0-setup.exe --autoupdate
.\rsi.exe install .\Notes-2.0.0-user.msi --autoupdate
```

**기존 설치가 있고, 앱 ID와 서명 인증서 지문이 같고, 새 패키지의 SemVer 우선순위가 높을 때만 진행합니다.** 미설치, 같은 버전, 이전 버전, 다른 서명자는 오류로 끝납니다. 설치 마법사와 완료 창은 열리지 않습니다. 기존 모듈 선택과 설정을 이어받습니다.

## 제작자 설정

Studio의 **프로젝트 → 자동 업데이트**에서 설정하거나 `installer.json`에 아래 항목을 넣고 다시 빌드합니다. 설치 파일의 서명이 이 설정도 보호합니다.

[다국어 설치](languages.md)에서는 이전에 저장한 설치 언어를 우선 사용합니다. 새 패키지에 그 언어가 없으면 새 설치와 같은 순서로 언어를 고릅니다. 필요하면 `--autoupdate --language en`처럼 지정하세요. 공지 원문을 입력하면 **다국어 → 프로젝트 문구**에서 `autoupdate.notice`를 번역할 수 있습니다. 공지 원문이 비어 있으면 번역만으로 공지가 표시되지는 않습니다.

```json
{
  "autoupdate": {
    "executable": "bin/Notes.exe",
    "args": ["--restore-session"],
    "notice": "",
    "timeout_secs": 15,
    "force_close": false
  }
}
```

![Studio에서 앱 재실행과 공지를 설정하는 화면](autoupdate.png)

| 항목 | 동작 |
| --- | --- |
| `executable` | 설치 폴더 기준 EXE 상대 경로. 비우면 시작 메뉴와 바탕 화면 순으로 첫 EXE 바로 가기를 사용합니다. 바로 가기도 없으면 선택한 모듈에 EXE가 하나만 있어야 합니다. |
| `args` | 재실행 때 전달할 문자열 배열. Studio에서는 한 줄에 하나씩 입력합니다. 셸을 거치지 않습니다. 암호나 토큰을 넣지 마세요. |
| `notice` | 기본값은 빈 문자열입니다. 내용을 넣으면 작업 전에 한 번 확인을 받습니다. 취소하면 앱을 닫지 않습니다. `--silent`로 실행하면 공지 확인이 필요한 업데이트는 중단됩니다. |
| `timeout_secs` | 정상 종료 대기 시간입니다. 기본 15초, 1~120초 사이의 정수를 사용합니다. |
| `force_close` | 기본값 `false`에서는 앱이 종료되지 않으면 업데이트를 중단합니다. `true`이면 대기 후 아직 남은 대상에 한해 [강제 종료](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-terminateprocess)를 요청합니다. 저장하지 않은 작업이나 앱 상태가 손상될 수 있습니다. |

재실행 파일은 새 패키지에서 선택한 로컬·OTA·소스 빌드 모듈에 들어 있어야 합니다. 설정으로 보존되는 파일, JS로 만든 파일, 설치 폴더 밖의 파일은 대상에서 제외합니다. `--autoupdate`에서는 잘못된 경로나 모호한 대상이면 기존 앱의 종료 전에 중단합니다. 실행할 파일을 필수 모듈에 넣고 명시적으로 지정하면 버전별 모듈 구성이 바뀌어도 안정적으로 동작합니다.

[일반 설치 마법사의 유지 관리](maintenance.md#실행-중인-앱-종료와-재시작)에도 실행 파일, 인수, 종료 대기 시간과 강제 종료 설정이 적용됩니다. 마법사에서는 설치기가 실행 중인 앱을 종료했고 실행 파일을 확인할 수 있을 때만 완료 화면에 **앱 다시 시작**이 표시됩니다. `notice`는 `--autoupdate` 전용입니다.

## 앱 연동

1. 앱 전용 다운로드 폴더에 설치 파일을 받습니다. 설치 파일을 실행하기 **전에** 앱에서 [Authenticode 서명과 예상 배포자 지문](signing.md)을 확인합니다. 앱 ID와 업데이트 대상 버전도 확인하세요. 예상 지문은 앱 등 신뢰하는 경로에서 가져옵니다. 다운로드 받은 파일이 스스로 출력하는 검증 결과에 의존하지 마세요.
2. 작업을 저장하고 앱의 자동 재시작 감시 기능을 잠시 중지합니다. 아래 예제처럼 검증을 마친 EXE를 별도 프로세스로 실행하세요. 앱에서 설정한 작업 폴더와 로그 폴더에는 절대 경로를 사용합니다.
3. 앱의 UI 스레드에서 업데이트 프로세스가 끝날 때까지 기다리면 정상 종료 요청을 처리할 수 없습니다. 메시지 루프를 유지하고 [WM_CLOSE](https://learn.microsoft.com/en-us/windows/win32/winmsg/wm-close)를 받으면 저장 후 종료합니다. 창이 없는 작업 프로세스나 트레이 앱은 앱 자체의 종료 절차로 함께 정리하세요. 호출한 앱이 먼저 종료해도 업데이트 완료 후 새 앱이 실행됩니다.

```rust
use std::{io, path::Path, process::{Child, Command, Stdio}};

// 서명과 대상 제품을 검증한 절대 경로를 전달합니다.
fn start_update(verified_setup: &Path, log: &Path) -> io::Result<Child> {
    Command::new(verified_setup)
        .arg("--autoupdate")
        .arg("--log").arg(log)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}
```

공지가 필요한 릴리스라면 확인 전에 호출 앱이 스스로 종료되지 않도록 하세요. 앱이 강제로 닫히는 작업 그룹에 설치 프로세스도 속해 있다면 앱 종료 시 설치가 중단될 수 있습니다. 앱은 자체 종료 시 업데이트 프로세스를 정리 대상에서 제외해야 합니다.

## 실행 순서와 범위

1. 기존 설치 폴더에서 다른 설치 작업을 잠시 차단하고 설치 기록·버전·서명자를 대조합니다. 자동 업데이트는 등록된 설치 경로를 그대로 사용합니다. 등록을 끄고 기본 경로가 아닌 곳에 설치했다면 `--dir "D:\Apps\Notes"`처럼 실제 설치 폴더를 지정하세요.
2. 시스템 요구 사항과 동의 조건을 검사하고 필요한 경우에만 공지를 표시합니다. [사용권 계약](eula.md)의 원문과 선택한 언어로 표시한 제목·본문, 표시한 약관에 사용한 변수값이 모두 동일한 경우에만 기존 동의를 적용합니다. `{directory}`를 사용한 약관은 매번 동의가 필요합니다. 새 약관에는 동의를 받은 뒤 `--accept-license`를, 신뢰하는 소스 빌드에는 `--allow-build`를 전달해야 합니다. 동의 없이 필요한 작업은 중단됩니다.
3. [OTA 다운로드와 빌드](remote.md), 파일 준비, 설치 훅을 마치고 재실행할 EXE와 기존 파일의 충돌을 확인합니다. 이 시점까지 기존 앱은 계속 사용할 수 있습니다.
4. 이전 설치 기록의 EXE 경로와 해시를 검사하고 [실행 이미지 경로](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-queryfullprocessimagenamew), 사용자, 세션을 대조합니다. 일치하는 모든 인스턴스와 설치된 보조 프로그램 창에 종료를 요청합니다. 다른 폴더의 동명 앱, 별도로 설치한 런타임, 다른 사용자와 세션, 관리자 권한 앱, 시스템 서비스는 종료하지 않습니다. 업데이트도 현재 사용자의 일반 권한으로 실행해야 합니다.
5. 앱 종료 후 최종 저장된 설정으로 [마이그레이션](maintenance.md)을 실행합니다. JS 훅에서 `ctx.autoupdate`로 이 실행 경로를 구분할 수 있습니다. 이전 앱이 다시 시작됐는지 확인하고 파일과 Windows 설정을 반영합니다.
6. 변경 사항을 확정한 뒤 설치된 실행 파일의 해시를 재확인합니다. 새 EXE의 상위 폴더에서 지정한 인수로 한 번만 실행합니다. 앱이 여러 개 열려 있었어도 재실행은 한 번입니다.

## 사전 확인과 실패 처리

신뢰할 수 있는 위치의 `rsi.exe` 0.4.0 이상을 쓰면 설치 파일을 직접 실행하기 전에 예상 작업을 확인할 수 있습니다. 정식 배포용 예제에서 `$pin`은 앱에 내장한 인증서 SHA-256 값입니다.

```powershell
$rsi = 'C:\Tools\RSInstaller\rsi.exe'
$setup = 'C:\Updates\Notes-2.0.0-setup.exe'
$metadata = & $rsi verify $setup --require-trusted --certificate-sha256 $pin --json | ConvertFrom-Json
if ($LASTEXITCODE -ne 0 -or $metadata.project.app.id -cne 'com.example.notes') {
    throw 'Unexpected package or signer'
}
& $rsi plan $setup --autoupdate --require-trusted --certificate-sha256 $pin --json
if ($LASTEXITCODE -ne 0) { throw 'Update unavailable' }
& $rsi install $setup --autoupdate --require-trusted --certificate-sha256 $pin --log .\update.jsonl
```

- `plan`은 앱을 종료하지 않습니다. `autoupdate.running_pids`, `notice`, `requires_confirmation`, `timeout_secs`, `force_close`를 확인할 수 있습니다. 압축을 풀어야 단일 EXE를 결정할 수 있으면 `executable`은 `null`입니다. 실제 실행 때 대상 프로세스를 다시 확인합니다.
- `--log`는 진행과 최종 결과를 JSONL 파일에 추가합니다. 성공 시 종료 코드 0과 `action: "update"`, `autoupdate.closed_pids`, `autoupdate.restarted`, 새 프로세스의 `autoupdate.pid`를 반환합니다. 재실행 성공은 프로세스 생성까지를 뜻합니다. 시작 완료 확인은 앱에서 처리하세요.
- 취소·오류는 종료 코드 1과 `error`로 보고합니다. 앱 종료 뒤 파일 반영에 실패하면 설치 엔진이 파일과 등록 변경을 되돌립니다. 이미 종료한 프로세스나 외부 빌드의 부수 효과는 복원하지 않습니다. 업데이트 확정 후 재실행만 실패하면 로그에 `Update committed, restart failed`가 표시됩니다. 이때는 새 버전을 직접 실행하세요.
- `--silent`만 사용하면 일반 [버전별 유지 관리](maintenance.md)가 적용됩니다. `--autoupdate`는 사용자용 공통 엔진이 처리합니다. Windows Installer 자체 명령인 `msiexec`에는 이 옵션이 없습니다. 설치 대상 폴더 안에서 교체될 실행 파일을 업데이트 도구로 사용하면 파일이 잠길 수 있으므로 독립된 경로에서 실행하세요.

Windows에서 `cargo test --locked --test autoupdate -- --include-ignored`를 실행하면 임시 프로젝트와 서명키로 여러 인스턴스, 보조 프로세스, 같은 이름의 다른 프로그램, 앱이 설치 파일을 시작하고 먼저 종료하는 상황을 재현합니다.
