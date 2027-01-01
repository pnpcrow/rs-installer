# 프로젝트와 자동화

## 한 프로젝트에서 EXE와 MSI 만들기

Studio의 **EXE + MSI 빌드**(Ctrl+B)는 프로젝트를 저장하고 두 설치 파일을 서명해 `dist`에 만듭니다. **프로젝트 → 패키지 형식 → EXE와 MSI 함께 빌드**를 끄면 이번 Studio 세션에서 **프로젝트 기본 형식**만 빌드합니다. 이 선택은 `installer.json`에 저장되지 않습니다. **미리 보기**(F5)로 설치 단계를 진행하고 **배포 요약**으로 기본 모듈과 설치 범위를 확인할 수 있습니다.

CLI의 `rsi build`는 기본적으로 `package_format` 한 가지를 빌드합니다. `--both`를 지정하면 EXE에 같은 빌드에서 생성한 서명된 MSI가 포함됩니다. 둘 중 하나만 실행하면 됩니다. 두 형식의 설치 화면을 비교하려면 각각 실행해 설치를 시작하기 전에 닫으세요.

```powershell
$result = rsi build .\Notes --both --json | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw '설치 파일 빌드 실패' }
$result.exe.output
$result.msi.output
rsi verify $result.exe.output
rsi verify $result.msi.output
```

두 형식 모두 `scope`에 따라 기능이 달라집니다.

| 설치 범위 | 설치 경로 | 지원 기능 |
| --- | --- | --- |
| `user` · 현재 사용자 | 기본값 `%LOCALAPPDATA%\Programs\<app.install_dir>`, 새로 설치할 때만 변경 가능 | 로컬 파일, OTA 다운로드, 소스 빌드, JavaScript 훅, 앱 자동 업데이트, HKCU |
| `machine` · 모든 사용자 | `%ProgramFiles%\<app.install_dir>`로 고정 | Windows Installer가 관리자 권한으로 로컬 파일과 HKLM을 배포하고 서비스 등록과 드라이버 파일 배포를 처리 |

모든 사용자용 설치는 사용자 지정 JavaScript를 실행하지 않습니다. 훅이 필요 없는 프로젝트는 기본 예제를 그대로 두거나 스크립트를 비워 두세요. 사용자 지정 코드를 프로젝트에 보관하면서 배포에서 제외하려면 `msi_ignore_script`를 `true`로 설정합니다. [드라이버 저장소 등록](drivers.md)은 별도의 관리자 작업입니다.

## 프로젝트 파일

`rsi init <폴더> --id <앱ID> --name <표시이름> [--language ko|en] [--theme ferris]`로 시작합니다. 프로젝트를 열기 전 출처를 확인하세요. 파일 경로는 프로젝트를 기준으로 하고, 대상 경로는 설치 폴더를 기준으로 합니다. 구분자는 `/`와 `\` 모두 허용됩니다. JSON 안에서 역슬래시는 두 번 씁니다.

| 필드 | 사용법 |
| --- | --- |
| `format` | 현재 값은 `1` |
| `package_format`, `scope` | 기본 형식 `exe` 또는 [`msi`](msi.md), 설치 범위 `user` 또는 `machine`. 기본값은 `exe`, `user`. `init`에서 `--package-format`, `--scope`로 각각 지정 |
| `services`, `drivers` | 모든 사용자용 [Win32 서비스](msi.md)와 [제조사 드라이버](drivers.md) 배열 |
| `msi_ignore_script` | 기본값 `false`. `true`이면 MSI와 이를 포함하는 EXE에서 JavaScript 훅을 제외. 동시 빌드 시 양쪽 모두 적용 |
| `settings.files` | [유지할 설정 파일](maintenance.md)의 설치 후 상대 경로 배열. 예시 `["config/preferences.json", "settings.ini"]` |
| `autoupdate` | [현재 사용자 자동 업데이트](autoupdate.md) 후 다시 실행할 `executable`, `args`와 선택 공지 `notice`, 종료 정책 `timeout_secs`, `force_close` |
| `app` | 고유한 `id`, 표시용 `name`, SemVer `version`, `publisher`, `description`, 기본 설치 하위 폴더 `install_dir`. MSI를 포함하는 빌드는 게시자와 숫자로만 구성된 `major.minor.patch` 버전(최대 `255.255.65535`) 필요 |
| `wizard_language` | 프로젝트 원문과 기본 마법사 언어. `ko` 또는 `en` |
| `localization` | [다국어 설치](languages.md)에 사용할 `translations`와 Windows 표시 언어 감지(`auto_detect`), 첫 화면의 언어 드롭다운(`show_selector`) 설정. CLI에서 `rsi language`로 번역 JSON을 내보내거나 가져오기 |
| `icon` | 설치 프로젝트 안의 ICO 또는 PNG 경로. 생략하거나 빈 문자열이면 [앱 EXE에서 자동 선택](themes.md) |
| `theme` | `accent`, `background`, `foreground`, `sidebar`는 #RRGGBB, `layout`은 `sidebar`·`top`·`minimal`·`poster`, `radius`는 0–40, `font`는 설치 PC의 글꼴 |
| `theme.chromeless` | 설치 마법사의 기본 창 테두리와 제목 표시줄을 숨기려면 `true`. 기본값은 `false` |
| `theme.resizable` | 설치 창의 크기 조절과 최대화를 허용하는 기본값은 `true`. `false`로 지정하면 820×540 논리 픽셀로 고정하고 전체 화면 전환도 제한 |
| `theme.backdrop` | 전체 단계에 적용할 배경. 기본값 `none`, 내장 그림 `ferris`, 사용자 파일 `image`. 파일은 `theme.background_image`에 프로젝트 상대 경로로 지정 |
| `theme.image_fit`, `theme.image_position` | 크기는 `contain`(맞추기) 또는 `cover`(채우기). 위치는 `auto`, `left`, `center`, `right` |
| `theme.content_position` | 포스터 본문과 버튼을 `left` 또는 `right`(기본값)에 배치 |
| `theme.welcome_art` | [시작 일러스트](themes.md)를 `ferris`, `package`, `none` 중에서 선택. 새 프로젝트의 기본값은 `ferris`, 필드가 없는 기존 프로젝트는 `package` |
| `steps` | 각 단계는 `kind`, `title`, `body`, `next`로 구성. `next`가 비어 있으면 자동 버튼 문구 사용 |
| `modules` | 공통 필드는 `id`, `name`, `description`, `required`, `selected`, `depends`, `kind`, `target` |
| `modules[].tls` | `download`, `build` 모듈의 [HTTPS 인증서 설정](remote.md#https-인증서-내장). `mode`는 `ca` 또는 `server`이고 `certificates`는 인증서 배열입니다. 생략하면 시스템 인증서 저장소를 사용합니다. 모든 모듈 다운로드 URL은 HTTPS여야 합니다. |
| `requirements` | `min_free_mb`는 설치 드라이브 최소 여유 공간(MiB), `tools`는 PATH에서 찾을 실행 파일 이름 배열 |
| `script` | UTF-8 JavaScript 파일. 기본값은 `hooks.js` |
| `register_uninstaller` | Windows 설치된 앱 목록에 등록. 기본값은 `true` |
| `shortcuts` | 예시 항목 `{"location":"start_menu","name":"Notes","path":"bin/notes.exe"}`. `desktop`도 지원 |
| `registry` | 현재 사용자 HKCU 또는 모든 사용자 HKLM 문자열 값. 유지할 설정 예시 `{"key":"Software\\Example\\Notes","name":"Theme","value":"light","preserve":true}` · [기존 값과 충돌 처리](maintenance.md#레지스트리-값이-이미-있는-경우) |

단계는 `welcome`, `license`, `components`, `directory`, `review`, `custom`, `install`, `finish` 중에서 선택합니다. `custom`은 여러 개 둘 수 있습니다. 최소 한 개의 사전 단계 뒤에 `install`과 `finish`를 순서대로 둡니다. 선택 사항인 [사용권 계약](eula.md)은 `steps`의 `license` 단계에 전문을 저장하며 `welcome` 바로 뒤에 위치합니다. 시작 단계가 없으면 첫 단계입니다. 문구에 `{name}`, `{version}`, `{publisher}`, `{description}`, `{directory}`를 쓸 수 있습니다. 레지스트리 값에서는 이름, 버전, 설치 경로를 지원합니다.

`kind: "local"` 모듈은 `path` 아래 파일을 재귀적으로 포함합니다. 폴더 입력에서는 `target`이 대상 폴더이고 빈 값은 설치 루트입니다. 단일 파일 입력에서는 `target`이 새 파일명까지 포함한 경로이고 빈 값은 원래 파일명입니다. 심볼릭 링크·정션·상위 경로와 키 파일은 패키지에 넣을 수 없습니다. 동일 대상 파일에 두 번 쓰면 중단됩니다. 원격 모듈은 [다운로드·소스 빌드](remote.md)를 참고하세요.

## 바탕화면 실행 아이콘

EXE와 MSI 모두 설치가 끝나면 **바탕화면에 실행 아이콘 만들기**를 기본으로 선택합니다. 처음 설치할 때 체크를 해제하고 마치면 아이콘을 만들지 않습니다. 이 선택은 이후 복구와 업데이트에도 반영됩니다. 시작 메뉴 바로가기는 별도로 관리합니다.

Studio의 **프로젝트 → 바로 가기**에서 위치를 **바탕 화면**으로 선택하고 설치 폴더 기준으로 EXE 경로를 입력하세요. CLI에서는 다음과 같이 지정할 수 있습니다. 이 명령은 기존 바로가기 목록 전체를 교체합니다.

```powershell
rsi set .\Notes /shortcuts '[{"location":"start_menu","name":"Notes","path":"bin/notes.exe"},{"location":"desktop","name":"Notes","path":"bin/notes.exe"}]'
```

- 바탕화면 EXE를 여러 개 지정하면 체크박스 하나로 함께 선택합니다. 지정하지 않으면 시작 메뉴의 EXE, 자동 업데이트 실행 파일 순서로 찾습니다. 둘 다 없으면 실행 대상이 하나일 때만 자동으로 제안합니다.
- 실행 대상이 없으면 체크박스를 표시하지 않습니다. 서비스 실행 파일이나 설정으로 보호한 파일은 자동으로 제안하지 않습니다. Studio 미리 보기는 프로젝트에 입력된 경로를 사용하므로 폴더나 압축 파일 안에서 설치 시점에 확인되는 EXE는 실제 설치 완료 화면에서만 표시될 수 있습니다.
- 새로 무인 설치할 때는 프로젝트에서 명시한 바로가기만 만듭니다. 공통 엔진은 설치 기록에, 네이티브 MSI는 Windows Installer의 기능 선택에 상태를 저장합니다. 모든 사용자용 네이티브 패키지는 공용 바탕화면을 변경할 때 관리자 권한이 필요할 수 있습니다.
- 완료 화면에서 바로가기 생성에 실패하면 설치된 앱은 유지됩니다. [같은 이름의 기존 바로가기](maintenance.md#기존-바로가기와-이름이-같은-경우)를 확인하고 **다시 시도**하거나 **바로가기 설정 건너뛰기**를 선택하세요.

## CLI 계약

기본 결과는 UTF-8 JSON입니다. `--json`은 한 줄로 출력합니다. 진행 상황과 실행 오류는 stderr로 분리됩니다. 실행 중 오류가 발생하면 0이 아닌 종료 코드를 반환합니다. `--log 경로`를 지정하면 진행과 결과가 JSON Lines로 추가됩니다. 명령행 구문 오류나 도움말은 일반 텍스트입니다.

| 명령 | 역할 |
| --- | --- |
| `rsi schema` | 프로젝트의 JSON Schema 출력 |
| `rsi themes` | 스튜디오와 공유하는 테마 템플릿의 ID, 표시 이름, 전체 설정을 JSON 배열로 출력 |
| `rsi eula <폴더>` | 현재 사용권 계약 단계 또는 `null` 출력. `--standard`로 기본 문안 적용, `--file <경로>`로 자체 약관 불러오기, `--remove`로 삭제 |
| `rsi tls <폴더> <모듈ID>` | 모듈의 HTTPS 검증 설정 조회. `--ca <파일>`로 신뢰할 CA 지정, `--server <파일>`로 서버 인증서 고정, `--remove`로 시스템 인증서 검증 복원 |
| `rsi get <폴더> [/app/version]` | 전체 또는 JSON Pointer로 선택한 값 읽기 |
| `rsi set <폴더> /app/version -` | 기존 값을 JSON으로 교체. 마지막 인수가 `-`이면 표준 입력을 읽음 |
| `rsi apply <폴더>` | stdin의 JSON Merge Patch 적용. 객체는 병합, 배열은 전체 교체, null은 필드 제거 |
| `rsi script <폴더> [--write]` | 스크립트 읽기 또는 stdin으로 교체. 저장 전 JS 구문 확인 |
| `rsi validate <폴더>` | 구문·파일·의존성·원격 설정 검사. 원격 주소에 연결하거나 훅을 실행하지 않음 |
| `rsi plan <폴더 또는 EXE·MSI>` | 선택 결과, 의존 순서, 실행 명령, 관리자 권한 필요 여부와 서비스·드라이버 설정 출력 |
| `rsi legacy <등록 키> --strategy cleanup --executable bin/App.exe` | 현재 사용자의 기존 앱 정보를 읽고 [전환 규칙](migration.md)을 JSON으로 출력. `uninstall`은 등록된 제거 EXE를 확인하고 `msi`는 ProductCode를 사용 |
| `rsi hash <파일>` | SHA-256 출력 |
| `rsi prefetch <폴더 또는 EXE·MSI>` | 선택한 원격 입력만 검증해 재사용할 캐시에 저장 |
| `rsi build <폴더> [--both]` | 기본 형식 하나를 서명하거나 `--both`로 두 파일을 함께 서명. 단일 출력 경로는 `output`, 동시 출력은 `exe.output`과 `msi.output` |
| `rsi verify <EXE·MSI>` | 설치 파일 서명, 내장 프로젝트, 파일 SHA-256 확인 |
| `rsi install <EXE·MSI>` | [설치 버전 감지](maintenance.md). `--mode install|update|repair|reinstall|rollback`으로 작업 지정. 무인 롤백 시 `--accept-rollback` 필수 |
| `rsi install <EXE·MSI> --autoupdate` | 현재 사용자용 앱의 구버전 프로세스를 닫고 업데이트한 뒤 다시 실행. `setup.exe --autoupdate`로도 실행 가능 |
| `rsi audit <설치경로>` | RS Installer 설치 기록이 있는 경로에서 `healthy`, `missing`, `changed` 확인. 자동화에서는 `healthy` 값을 검사 |
| `rsi repair <EXE·MSI>` | 같은 버전의 누락 파일·설정 복구. 수정된 프로그램 파일도 교체하려면 `install --mode reinstall` |
| `rsi uninstall <EXE·MSI>` | RS Installer가 관리하는 변경 파일은 남김. [Windows Installer가 직접 관리하는 구성 요소](msi.md)는 수정한 파일도 삭제할 수 있음 |
| `rsi driver <폴더 또는 설치한 EXE·MSI> <id>` | INF·CAT 검증과 계획 출력. 관리자 권한에서 `--apply`로 적용 |

### 설치 실행 옵션

두 형식에 같은 옵션을 전달하려면 `rsi install .\setup.exe` 또는 `rsi install .\setup.msi`를 사용합니다. 생성한 설치 EXE 자체도 `install`, `repair`, `uninstall`, `plan`, `verify`, `prefetch`를 지원합니다. 이때 EXE 경로 인수는 생략합니다. Windows GUI 실행 파일의 종료 코드와 출력을 수집할 때는 프로세스가 끝날 때까지 기다리고 출력을 리디렉션하거나 `rsi.exe`로 호출하세요. [Windows Installer 전용 옵션](msi.md)은 별도로 설명합니다.

- `--modules a,b`는 기본 선택을 대체합니다. 필수 요소와 전이 의존성은 항상 추가합니다. 복구·제거는 설치 기록에 따릅니다.
- `--dir 폴더`로 현재 사용자용 앱을 처음 설치할 위치를 지정합니다. 생략하면 등록된 설치 경로나 기본 경로를 조회합니다. [유지 관리](maintenance.md)에서는 기존 설치 경로만 사용할 수 있습니다. Windows에 등록하지 않은 사용자 지정 폴더는 `--dir`로 다시 지정하세요. 모든 사용자용 설치는 경로가 고정됩니다.
- `--var key=value` 형식의 키는 영문자·숫자로 시작하는 ASCII 식별자여야 합니다. 예를 들어 `--var channel=beta`를 전달하면 `ctx.variables.channel`에서 읽습니다. 여러 번 지정할 수 있고 설치 기록에 저장되므로 비밀값을 전달하지 마세요.
- `--accept-license`, `--allow-build`는 무인 실행에서 동의를 명시합니다. 리페어는 기존 약관 동의를 유지합니다. 소스 빌드를 다시 실행하는 경우 빌드 동의가 필요합니다. 기본 임시 다운로드와 빌드 파일은 작업 종료 시 정리합니다. 캐시를 재사용하려면 [`prefetch`, `--cache`, `--offline`](remote.md)을 사용하세요.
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
| `startup(ctx)` | 새 설치·업데이트·재설치·다운그레이드의 `afterInstall` 직후. [로그인 시 자동 실행](#로그인-시-자동-실행)에 사용할 실행 파일과 인수 반환 |
| `migrateSettings(ctx)` | [업데이트](maintenance.md)와 [이전 설치 전환](migration.md) 시 `afterInstall` 이후, 기존 앱 제거와 설치 폴더 반영 전 |
| `beforeUninstall(ctx)` | 기존 파일을 제거하기 전. 파일 생성 불가 |

`ctx`에는 `app`, `directory`, `modules`(ID 배열), `module`(현재 ID 또는 null), `os`, `arch`, `language`, `variables`, `operation`, `previousVersion`, `settingsVersion`, `upgrading`, `repairing`, `autoupdate`가 있습니다. `ctx.autoupdate`는 앱에서 `--autoupdate`로 실행한 경우에만 참입니다. `log(text)`는 진행 로그를 남깁니다. `writeFile(relativePath, text)`와 `writeIni(relativePath, sections)`는 임시 폴더에 UTF-8 파일을 만들고 관리 목록에 포함합니다. 설정 변환 단계에서 선언한 기본 설정 파일을 교체할 수 있습니다. 다른 훅에서는 중복 경로를 거부합니다. 복구할 파일이 없으면 설치 훅은 실행되지 않습니다.

Node.js의 `require`, 브라우저 DOM, 셸, 호스트 파일 시스템 API를 제공하지 않습니다. 반복 횟수·재귀 깊이·출력 크기를 제한합니다. JavaScript 엔진 자체는 강한 격리 경계가 아니므로 신뢰하는 프로젝트만 사용하세요.

## 로그인 시 자동 실행

완료 화면의 **시스템 실행시 자동으로 실행**은 처음에는 꺼져 있습니다. 사용자가 선택하고 설치를 마치면 설치기가 [현재 사용자의 Windows 시작프로그램 폴더](https://support.microsoft.com/en-us/windows/experience/startup-boot/configure-startup-applications-in-windows)에 바로가기를 만듭니다. 다음 로그인부터 Windows가 이 바로가기로 앱을 실행합니다. **앱 다시 시작**은 설치 직후 앱을 한 번 여는 별도 선택입니다.

1. Studio의 **프로젝트 → 패키지 형식**에서 설치 범위를 **현재 사용자**로 설정합니다. MSI를 함께 빌드한다면 **EXE와 MSI 모두에서 JavaScript 훅 제외**를 해제합니다. 이 기능은 스크립트를 포함하는 사용자용 EXE와 공통 엔진 MSI에서 지원합니다.
2. **스크립트 → 스크립트 도우미 → 로그인 시 자동 실행**에서 **일반 실행** 또는 **백그라운드 실행 · --background**를 선택하고 **startup(ctx)**를 누릅니다. 함수가 이미 있으면 해당 위치로 이동합니다.
3. 실행 파일과 인수를 앱에 맞게 수정하고 빌드합니다. **미리 보기**와 `rsi validate`는 훅을 실행하지 않습니다. 설치기가 실제로 선택한 모듈의 파일을 준비한 뒤 반환값을 검증하므로 빌드한 설치 파일로도 확인하세요.

![Studio 스크립트 도우미에서 자동 실행 예제 선택](startup-script.png)

### 실행 방법 지정

아래 예제 중 하나를 사용하세요. `executable`은 설치 폴더 기준 상대 경로입니다. 필수 모듈에 포함한 앱을 인수 없이 실행하려면 경로만 반환합니다.

```js
function startup(ctx) {
  return { executable: "bin/Notes.exe" };
}
```

기본 실행 파일로 백그라운드 모드를 시작하려면 앱이 지원하는 인수를 `args` 배열에 하나씩 넣습니다. `ctx.executable`은 설치기가 추천한 EXE 경로이며, 대상을 정할 수 없으면 `null`입니다.

```js
function startup(ctx) {
  if (!ctx.executable) return null;
  return { executable: ctx.executable, args: ["--background"] };
}
```

`--background`는 예시입니다. 이 인수의 동작은 앱에서 구현해야 합니다. 셸을 거치지 않으므로 공백이 있는 인수도 문자열 하나로 전달하세요. 인수는 설치 기록과 바로가기에 남으므로 암호나 토큰을 넣지 마세요.

선택 모듈의 앱이 설치될 때만 옵션을 제공하려면 `ctx.executables`에서 대상 경로를 확인하세요. 이 배열에는 선택한 모듈의 EXE 경로가 `/` 구분자로 표시됩니다. 설정 파일, 서비스 실행 파일, `writeFile`로 만든 파일은 제외됩니다. 목록에 없는 대상을 지정하면 설치가 중단됩니다.

```js
function startup(ctx) {
  const executable = "sync/NotesSync.exe";
  if (!ctx.executables.includes(executable)) return null;
  return { executable, args: ["--sync", "--profile", "Work Notes"] };
}
```

함수를 생략하거나 `null`을 반환하면 옵션이 표시되지 않습니다. 체크 여부는 사용자가 결정합니다. 이 훅에서는 `executable`과 `args`만 반환할 수 있으며 `log`, `writeFile`, `writeIni`를 호출할 수 없습니다.

![설치 완료 화면에서 자동 실행 여부 선택](startup-fresh.png)

### 유지 관리 시 선택 반영

- 업데이트·재설치·다운그레이드에서는 실행 경로와 인수가 그대로면 이전 선택을 유지합니다. 둘 중 하나가 바뀌면 사용자가 다시 동의해야 합니다. 무인 설치에서는 자동 실행을 새로 켜지 않습니다.
- 복구는 `startup(ctx)`를 다시 호출하지 않고 기존 설치 기록을 사용합니다.
- 사용자가 선택을 해제하거나 새 버전에서 자동 실행 옵션을 없애거나 앱을 제거하면 설치기가 만든 바로가기를 삭제합니다. 사용자가 수정한 바로가기는 보존합니다.
