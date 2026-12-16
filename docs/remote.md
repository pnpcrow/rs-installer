# 설치 시점의 다운로드와 소스 빌드

`installer.json`의 `modules`에 원격 모듈을 추가합니다. 설치 파일에는 주소, SHA-256과 빌드 방법이 들어갑니다. 설치할 컴포넌트와 그 의존성을 선택하면 해당 모듈의 데이터만 내려받습니다.

**소스 빌드에는 설치 사용자의 권한이 적용됩니다.** 배포자, 소스 ZIP, 빌드 스크립트와 의존성을 검토한 뒤 허용하세요. 해시를 고정하면 받은 파일이 지정한 버전과 일치하는지 확인할 수 있습니다. 외부 컴파일러나 빌드 스크립트는 파일을 변경하고 네트워크에 접근할 수 있으며 자체 변경 사항은 설치 롤백 범위를 벗어납니다.

## 모듈 설정 예시

기존 `core` 모듈 뒤에 다음 두 항목을 추가할 수 있습니다. 예시 주소와 해시 자리표시자는 실제 배포 값으로 교체하세요.

```json
[
  {
    "kind": "download",
    "id": "korean",
    "name": "한국어 리소스",
    "selected": true,
    "url": "https://downloads.example.org/1.0.0/ko.zip",
    "sha256": "<ko.zip의 SHA-256 64자리>",
    "archive": true,
    "target": "locales/ko"
  },
  {
    "kind": "build",
    "id": "helper",
    "name": "도우미 프로그램",
    "depends": ["core"],
    "selected": false,
    "url": "https://downloads.example.org/1.0.0/helper-source.zip",
    "sha256": "<helper-source.zip의 SHA-256 64자리>",
    "work_dir": "helper-1.0.0",
    "commands": [["cargo", "build", "--release", "--locked"]],
    "output": "target/release/helper.exe",
    "target": "bin/helper.exe"
  }
]
```

| 항목 | 경로와 동작 |
| --- | --- |
| `download` + `archive: true` | ZIP 내부 구조를 유지해 설치 경로 아래 `target` 폴더에 복사합니다. 빈 문자열은 설치 폴더를 뜻합니다. |
| `download` + `archive: false` | 단일 파일을 받아 `target`의 파일 이름으로 저장합니다. 예를 들어 `data/model.bin`을 지정합니다. |
| `build.work_dir` | 소스 ZIP을 푼 폴더에서 시작하는 상대 경로입니다. 빈 문자열은 ZIP의 최상위 폴더입니다. |
| `build.commands` | 각 배열의 첫 원소는 PATH에서 찾을 실행 도구 이름이고 나머지는 개별 인수입니다. 1개에서 32개까지 순서대로 실행합니다. 처음으로 실패한 명령에서 설치가 중단됩니다. |
| `build.output` | `work_dir` 기준으로 생성된 파일 하나 또는 폴더를 지정합니다. 파일이면 `target`에 설치 파일명까지 넣습니다. 폴더이면 내부 파일을 `target` 아래로 복사합니다. |

빌드 명령은 셸 확장 없이 실행되며 표준 입력을 받지 않습니다. Windows에서는 PATH에 등록된 폴더에서 `.exe`를 찾습니다. `.cmd`와 `.bat`는 직접 실행할 수 없습니다. 빌드 환경에 운영체제와 도구에 필요한 일부 환경 변수만 전달합니다. 설치용 프로젝트에 비밀 값을 넣으면 실행 파일에서 읽을 수 있으므로 주소나 인수에 토큰을 포함하지 마세요.

예시 Rust 프로젝트에는 `helper-1.0.0/Cargo.toml`, `Cargo.lock`과 `src/main.rs`가 있어야 합니다. 설치 대상에도 Cargo와 링커가 필요합니다. [Cargo 빌드 옵션](https://doc.rust-lang.org/cargo/commands/cargo-build.html)에서 잠금 파일과 오프라인 동작을 확인할 수 있습니다.

## 배포 및 오프라인 설치

1. 소스와 리소스를 ZIP으로 만들어 배포할 파일의 해시를 계산합니다. PowerShell의 `(Get-FileHash -Algorithm SHA256 .\ko.zip).Hash`를 사용할 수 있습니다.
2. 버전별 HTTPS 주소와 해당 해시를 프로젝트에 기록합니다. 파일이 바뀌면 해시를 갱신하고 설치 파일을 다시 빌드해 서명합니다. HTTP는 로컬 시험용 `127.0.0.1` 또는 `[::1]`에만 허용합니다.
3. 오프라인 배포 시 먼저 캐시를 준비합니다. `prefetch`는 ZIP을 풀거나 소스 명령을 실행하지 않습니다.

```powershell
rsi prefetch .\MyProject --modules core,korean,helper --cache .\module-cache
rsi build .\MyProject
$setup = (Get-ChildItem .\MyProject\dist\*-setup.exe | Select-Object -First 1).FullName
rsi install $setup --silent --offline --cache .\module-cache --modules core,korean,helper --allow-build --accept-license
```

설치 파일과 캐시 폴더를 함께 옮길 수도 있습니다. 설치 시 `--offline`은 캐시가 없거나 변조되면 중단합니다. 온라인 모드에서는 새 파일을 받습니다. 캐시의 기본 위치는 `%LOCALAPPDATA%\RSInstaller\cache`이며 파일 이름은 소문자 SHA-256입니다. 설치 파일에서 직접 실행할 때는 `setup.exe prefetch --cache .\module-cache`처럼 사용합니다.

오프라인 모드는 설치기의 다운로드를 차단합니다. 빌드에는 `CARGO_NET_OFFLINE=true`, `NPM_CONFIG_OFFLINE=true`, `PIP_NO_INDEX=1`도 설정합니다. 모든 외부 도구의 네트워크를 강제로 차단하지는 않습니다. 의존성까지 소스 ZIP에 포함하거나 대상 시스템에 미리 준비하세요.

## 제한과 검증

- 다운로드는 모듈당 2 GiB, ZIP은 최대 50,000개 항목과 압축 해제 후 8 GiB까지 지원합니다. 절대 경로, 상위 폴더 이동, 심볼릭 링크와 Windows 예약 이름은 거부합니다.
- 전송 중 연결 오류와 HTTP 429 또는 서버 오류는 최대 세 번까지 시도합니다. 해시가 다르면 캐시에 새 파일을 저장하지 않습니다.
- 연결 제한은 10초이고, 다운로드 시도 한 번은 최대 30분, 모듈의 빌드 명령 전체는 최대 1시간입니다. 빌드 취소 시 [프로세스 그룹 종료](https://docs.rs/command-group/latest/command_group/struct.GroupChild.html#method.kill)를 요청합니다.
- `cargo test remote::tests`로 해시 불일치, 재시도, 캐시 변조, ZIP 경로 검사와 실제 Rust 컴파일을 시험합니다. Windows에서는 `cargo test --test ota`로 설치 파일 제작부터 제거까지 검증합니다.
