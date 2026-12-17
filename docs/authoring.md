# 프로젝트와 자동화

## 프로젝트 파일

`rsi init <폴더> --id <앱ID> --name <표시이름> [--language ko|en] [--theme ferris]`로 시작합니다. 프로젝트를 열기 전 출처를 확인하세요. 파일 경로는 프로젝트를 기준으로 하고, 대상 경로는 설치 폴더를 기준으로 합니다. 구분자는 `/`와 `\` 모두 허용됩니다. JSON 안에서 역슬래시는 두 번 씁니다.

| 필드 | 사용법 |
| --- | --- |
| `format` | 현재 값은 `1` |
| `package_format`, `scope` | 기본값 `exe`, `user`. [MSI](msi.md)는 `user`와 `machine` 지원. `init`에서 `--package-format`, `--scope`로 지정 |
| `services`, `drivers` | 모든 사용자용 MSI의 [Win32 서비스](msi.md)와 [제조사 드라이버](drivers.md) 배열 |
| `msi_ignore_script` | 사용자 지정 JS를 MSI에서 제외하는 데 동의하면 `true`. 기본값 `false` |
| `settings.files` | [유지할 설정 파일](maintenance.md)의 설치 후 상대 경로 배열. 예시 `["config/preferences.json", "settings.ini"]` |
| `autoupdate` | [EXE 자동 업데이트](autoupdate.md) 후 다시 실행할 `executable`, `args`와 선택 공지 `notice`, 종료 정책 `timeout_secs`, `force_close` |
| `app` | 고유한 `id`, 표시용 `name`, SemVer `version`, `publisher`, `description`, 기본 설치 하위 폴더 `install_dir` |
| `wizard_language` | 기본 마법사 UI에 사용할 `ko` 또는 `en` |
| `icon` | 설치 프로젝트 안의 ICO 또는 PNG 경로. 생략하거나 빈 문자열이면 [앱 EXE에서 자동 선택](themes.md) |
| `theme` | `accent`, `background`, `foreground`, `sidebar`는 #RRGGBB, `layout`은 `sidebar`·`top`·`minimal`·`poster`, `radius`는 0–40, `font`는 설치 PC의 글꼴 |
| `theme.chromeless` | EXE의 기본 창 테두리와 제목 표시줄을 숨기려면 `true`. 기본값은 `false` |
| `theme.resizable` | EXE 설치 창의 크기 조절과 최대화를 허용하는 기본값은 `true`. `false`로 지정하면 820×540 논리 픽셀로 고정하고 전체 화면 전환도 제한 |
| `theme.backdrop` | 전체 단계에 적용할 배경. 기본값 `none`, 내장 그림 `ferris`, 사용자 파일 `image`. 파일은 `theme.background_image`에 프로젝트 상대 경로로 지정 |
| `theme.image_fit`, `theme.image_position` | 크기는 `contain`(맞추기) 또는 `cover`(채우기). 위치는 `auto`, `left`, `center`, `right` |
| `theme.content_position` | 포스터 본문과 버튼을 `left` 또는 `right`(기본값)에 배치 |
| `theme.welcome_art` | [시작 일러스트](themes.md)를 `ferris`, `package`, `none` 중에서 선택. 새 프로젝트의 기본값은 `ferris`, 필드가 없는 기존 프로젝트는 `package` |
| `steps` | 각 단계는 `kind`, `title`, `body`, `next`로 구성. `next`가 비어 있으면 자동 버튼 문구 사용 |
| `modules` | 공통 필드는 `id`, `name`, `description`, `required`, `selected`, `depends`, `kind`, `target` |
| `requirements` | `min_free_mb`는 설치 드라이브 최소 여유 공간(MiB), `tools`는 PATH에서 찾을 실행 파일 이름 배열 |
| `script` | UTF-8 JavaScript 파일. 기본값은 `hooks.js` |
| `register_uninstaller` | Windows 설치된 앱 목록에 등록. 기본값은 `true` |
| `shortcuts` | 예시 항목 `{"location":"start_menu","name":"Notes","path":"bin/notes.exe"}`. `desktop`도 지원 |
| `registry` | 현재 사용자 HKCU 또는 모든 사용자용 MSI의 HKLM 문자열 값. 유지할 설정 예시 `{"key":"Software\\Example\\Notes","name":"Theme","value":"light","preserve":true}` |

단계는 `welcome`, `license`, `components`, `directory`, `review`, `custom`, `install`, `finish` 중에서 선택합니다. `custom`은 여러 개 둘 수 있습니다. 최소 한 개의 사전 단계 뒤에 `install`과 `finish`를 순서대로 둡니다. 선택 사항인 [사용권 계약](eula.md)은 `steps`의 `license` 단계에 전문을 저장하며 `welcome` 바로 뒤에 위치합니다. 시작 단계가 없으면 첫 단계입니다. 문구에 `{name}`, `{version}`, `{publisher}`, `{description}`, `{directory}`를 쓸 수 있습니다. 레지스트리 값에서는 이름, 버전, 설치 경로를 지원합니다.

`kind: "local"` 모듈은 `path` 아래 파일을 재귀적으로 포함합니다. 폴더 입력에서는 `target`이 대상 폴더이고 빈 값은 설치 루트입니다. 단일 파일 입력에서는 `target`이 새 파일명까지 포함한 경로이고 빈 값은 원래 파일명입니다. 심볼릭 링크·정션·상위 경로와 키 파일은 패키지에 넣을 수 없습니다. 동일 대상 파일에 두 번 쓰면 중단됩니다. 원격 모듈은 [다운로드·소스 빌드](remote.md)를 참고하세요.

## CLI 계약

기본 결과는 UTF-8 JSON입니다. `--json`은 한 줄로 출력합니다. 진행 상황과 실행 오류는 stderr로 분리됩니다. 실행 중 오류가 발생하면 0이 아닌 종료 코드를 반환합니다. `--log 경로`를 지정하면 진행과 결과가 JSON Lines로 추가됩니다. 명령행 구문 오류나 도움말은 일반 텍스트입니다.

| 명령 | 역할 |
| --- | --- |
| `rsi schema` | 프로젝트의 JSON Schema 출력 |
| `rsi themes` | 스튜디오와 공유하는 테마 템플릿의 ID, 표시 이름, 전체 설정을 JSON 배열로 출력 |
| `rsi eula <폴더>` | 현재 사용권 계약 단계 또는 `null` 출력. `--standard`로 기본 문안 적용, `--file <경로>`로 자체 약관 불러오기, `--remove`로 삭제 |
| `rsi get <폴더> [/app/version]` | 전체 또는 JSON Pointer로 선택한 값 읽기 |
| `rsi set <폴더> /app/version -` | 기존 값을 JSON으로 교체. 마지막 인수가 `-`이면 표준 입력을 읽음 |
| `rsi apply <폴더>` | stdin의 JSON Merge Patch 적용. 객체는 병합, 배열은 전체 교체, null은 필드 제거 |
| `rsi script <폴더> [--write]` | 스크립트 읽기 또는 stdin으로 교체. 저장 전 JS 구문 확인 |
| `rsi validate <폴더>` | 구문·파일·의존성·원격 설정 검사. 원격 주소에 연결하거나 훅을 실행하지 않음 |
| `rsi plan <폴더 또는 EXE·MSI>` | 선택 결과, 의존 순서, 실행 명령, 관리자 권한 필요 여부와 서비스·드라이버 설정 출력 |
| `rsi hash <파일>` | SHA-256 출력 |
| `rsi prefetch <폴더 또는 EXE>` | 선택한 원격 입력만 검증해 캐시에 저장 |
| `rsi build <폴더>` | 단일 EXE 또는 MSI를 작성하고 서명. 검증이 끝난 결과만 dist에 게시 |
| `rsi verify <EXE·MSI>` | 설치 파일 서명, 내장 프로젝트, 파일 SHA-256 확인 |
| `rsi install <EXE·MSI>` | [설치 버전 감지](maintenance.md). `--mode install|update|repair|reinstall|rollback`으로 작업 지정. 무인 롤백 시 `--accept-rollback` 필수 |
| `rsi install <EXE> --autoupdate` | 설치된 구버전의 프로세스를 닫고 업데이트한 뒤 다시 실행. `setup.exe --autoupdate`로도 실행 가능 |
| `rsi audit <설치경로>` | EXE 설치 기록과 비교한 `healthy`, `missing`, `changed` 확인. 자동화에서는 `healthy` 값을 검사 |
| `rsi repair <EXE·MSI>` | 같은 버전의 누락 파일·설정 복구. 수정된 프로그램 파일도 교체하려면 `install --mode reinstall` |
| `rsi uninstall <EXE·MSI>` | EXE는 변경 파일을 남김. MSI는 수정한 관리 파일도 삭제할 수 있음 |
| `rsi driver <폴더 또는 설치한 MSI> <id>` | INF·CAT 검증과 계획 출력. 관리자 권한에서 `--apply`로 적용 |

### EXE 실행 옵션

생성한 설치 EXE 자체도 `install`, `repair`, `uninstall`, `plan`, `verify`, `prefetch`를 지원합니다. 이때 EXE 경로 인수는 생략합니다. Windows GUI 실행 파일의 종료 코드와 출력을 수집할 때는 프로세스가 끝날 때까지 기다리고 출력을 리디렉션하거나 `rsi.exe`로 호출하세요. [MSI 명령과 옵션](msi.md)은 별도로 설명합니다.

- `--modules a,b`는 기본 선택을 대체합니다. 필수 요소와 전이 의존성은 항상 추가합니다. 복구·제거는 설치 기록에 따릅니다.
- `--dir 폴더`는 설치 경로를 지정합니다. 생략하면 등록된 설치 경로나 기본 경로를 조회합니다. Windows에 등록하지 않은 사용자 지정 경로는 다시 지정하세요.
- `--var key=value` 형식의 키는 영문자·숫자로 시작하는 ASCII 식별자여야 합니다. 예를 들어 `--var channel=beta`를 전달하면 `ctx.variables.channel`에서 읽습니다. 여러 번 지정할 수 있고 설치 기록에 저장되므로 비밀값을 전달하지 마세요.
- `--accept-license`, `--allow-build`는 무인 실행에서 동의를 명시합니다. 리페어는 기존 약관 동의를 유지합니다. 소스 빌드를 다시 실행하는 경우 빌드 동의가 필요합니다. `--cache 폴더`, `--offline`은 원격 모듈의 캐시 사용을 제어합니다.
- `--certificate-sha256`으로 배포자 인증서를 고정하고 `--require-trusted`로 로컬 신뢰 검사도 요구합니다. [인증서 운영](signing.md) 지침을 확인하세요.

### PowerShell 7 예제

```powershell
$rsi = (Resolve-Path .\target\release\rsi.exe).Path
'"1.2.0"' | & $rsi set .\demo /app/version -
$modules = & $rsi get .\demo /modules | ConvertFrom-Json
$modules[0].description = 'Notes 필수 구성 요소'
@{modules = @($modules)} | ConvertTo-Json -Depth 10 | & $rsi apply .\demo
@'
function beforeInstall(ctx) {
  log(ctx.app.name + ' ' + ctx.app.version);
}
function afterInstall(ctx) {
  writeIni('settings.ini', {
    app: { channel: ctx.variables.channel || 'stable', language: ctx.language }
  });
}
'@ | & $rsi script .\demo --write
'{"settings":{"files":["settings.ini"]}}' | & $rsi apply .\demo
& $rsi validate .\demo
```

## JavaScript 실행 규칙

한 작업에서 하나의 Boa 실행 컨텍스트를 공유합니다. 훅은 동기식이며, 각 훅에서 `false`를 반환하거나 `fail(message)` 또는 예외를 사용하면 중단됩니다. 설치 파일과 설정을 실제로 바꾸기 전에 모든 설치 훅이 성공해야 합니다.

| 훅 | 시점 |
| --- | --- |
| `beforeInstall(ctx)` | 설치·복구 사전 검사 후 |
| `afterModule(ctx)` | 선택한 모듈 하나를 임시 폴더에 준비한 뒤, 의존성 순서대로 호출 |
| `afterInstall(ctx)` | 모든 파일 준비 후, 설치 경로에 반영하기 전 |
| `migrateSettings(ctx)` | 업데이트 시 `afterInstall` 이후, 설치 폴더 반영 전. [설정 변환 예제](maintenance.md) |
| `beforeUninstall(ctx)` | 기존 파일을 제거하기 전. 파일 생성 불가 |

`ctx`에는 `app`, `directory`, `modules`(ID 배열), `module`(현재 ID 또는 null), `os`, `arch`, `language`, `variables`, `operation`, `previousVersion`, `settingsVersion`, `upgrading`, `repairing`, `autoupdate`가 있습니다. `ctx.autoupdate`는 앱에서 `--autoupdate`로 실행한 경우에만 참입니다. `log(text)`는 진행 로그를 남깁니다. `writeFile(relativePath, text)`와 `writeIni(relativePath, sections)`는 임시 폴더에 UTF-8 파일을 만들고 관리 목록에 포함합니다. 설정 변환 단계에서 선언한 기본 설정 파일을 교체할 수 있습니다. 다른 훅에서는 중복 경로를 거부합니다. 복구할 파일이 없으면 설치 훅은 실행되지 않습니다.

Node.js의 `require`, 브라우저 DOM, 셸, 호스트 파일 시스템 API를 제공하지 않습니다. 반복 횟수·재귀 깊이·출력 크기를 제한합니다. JavaScript 엔진 자체는 강한 격리 경계가 아니므로 신뢰하는 프로젝트만 사용하세요.
