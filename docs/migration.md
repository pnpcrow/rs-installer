# 다른 설치 도구로 설치한 앱 전환

0.13.0부터 현재 사용자용 EXE와 MSI에 이전 설치 전환 규칙을 넣을 수 있습니다. 이미 같은 RS Installer 앱의 설치 기록이 있으면 [일반 유지 관리](maintenance.md)를 우선합니다. 전환 규칙이 없거나 해당 앱이 설치되어 있지 않으면 기존 신규 설치 절차를 따릅니다.

## 전환 방식 선택

| 상황 | 선택할 방식 | 기존 설치 처리 |
| --- | --- | --- |
| 이전 앱의 파일 구성을 알고 있고 사용자 파일을 그대로 두려는 경우 | `cleanup` · 지정 파일만 정리 | 기존 앱의 실행 파일을 확인하고, 명시한 파일과 Windows의 이전 앱 등록만 정리합니다. 새 설치 등록이 실패하면 파일과 등록을 되돌립니다. |
| Inno Setup 등 기존 도구의 제거 절차가 필요한 경우 | `uninstall` · 기존 제거 프로그램 실행 | 등록된 제거 EXE의 경로와 SHA-256을 확인하고, 제작자가 지정한 인수로 실행합니다. |
| 기존 제품이 Windows Installer로 등록된 경우 | `msi` · 기존 MSI 제품 제거 | 기존 제품의 ProductCode를 확인하고 [Windows Installer의 제거 명령](https://learn.microsoft.com/en-us/windows/win32/msi/standard-installer-command-line-options) `msiexec /x {ProductCode} /qn /norestart`를 실행합니다. |

**기존 제거 프로그램이 실행된 후에는 이전 앱을 자동 복원할 수 없습니다.** 사용자 설정과 작업 파일을 백업한 뒤, 실제 배포한 이전 버전으로 전환을 시험하세요. 설치기는 모듈 다운로드, 소스 빌드, 설치 훅과 설정 변환을 먼저 마칩니다. 사용자가 전환에 동의해도 이 준비 과정에서 실패하면 기존 앱을 제거하지 않습니다.

## Studio에서 규칙 만들기

1. 신뢰할 수 있는 이전 버전을 일반 사용자 계정에 설치합니다. **프로젝트 → 설정 유지**에서 보존할 설정 파일의 상대 경로를 지정합니다.
2. **프로젝트 → 이전 설치 전환 → 규칙 추가**를 선택합니다. EXE는 `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall` 바로 아래의 키 이름을 입력합니다. 예를 들어 Inno Setup 앱이라면 `MyApp_is1`일 수 있습니다. MSI는 중괄호를 포함한 ProductCode를 입력합니다. Windows의 [제품별 제거 등록 정보](https://learn.microsoft.com/en-us/windows/win32/msi/uninstall-registry-key)를 참고하세요.
3. 파일만 정리할 때는 기존 앱의 실행 파일 경로도 입력합니다. **설치 정보 읽기**를 누르면 제품명, 게시자, 버전, 필요한 EXE의 경로와 해시를 가져옵니다. 제작자 PC의 절대 경로는 저장하지 않습니다. 조회와 미리 보기에서는 파일이나 앱 등록을 변경하지 않습니다.
4. 방식별로 아래 내용을 채우고 **미리 보기**로 안내 화면을 확인한 뒤 **검증 → EXE + MSI 빌드**를 실행합니다.

![Studio에서 기존 앱의 실행 파일과 정리할 파일을 지정한 모습](migration-settings.png)

### 지정 파일만 정리

- 설치 폴더를 기준으로 파일을 한 줄에 하나씩 입력합니다. 새 버전에서 교체할 기존 파일과 이전 버전에서만 사용한 파일을 모두 적습니다. 필요하면 예전 제거 프로그램과 그 데이터 파일도 포함하세요.
- 누락된 정리 대상은 건너뜁니다. 신원 확인용 EXE는 반드시 있어야 합니다. 폴더 전체, 와일드카드, 상위 경로, 링크, 설정 파일은 지정할 수 없습니다. 기존 앱 등록에 하위 키가 있으면 제거 프로그램 방식을 사용하세요.
- 앱을 닫은 뒤 진행합니다. 정리 목록 밖의 기존 파일이나 다른 설치 도구의 바로가기와 충돌하면 임의로 덮어쓰지 않습니다. 같은 이름의 시작 메뉴 바로가기 등도 이전 도구가 정리해야 한다면 제거 프로그램 방식을 선택하세요.

### EXE 또는 MSI 제거

EXE는 등록된 `UninstallString`에서 설치 폴더 안의 실행 파일을 확인합니다. 레지스트리에 함께 저장된 인수는 사용하지 않습니다. 필요한 인수를 한 줄에 하나씩 지정하세요. 예를 들어 Inno Setup 제거 프로그램에서는 [지원되는 명령행 옵션](https://jrsoftware.org/ishelp/topic_uninstcmdline.htm)을 확인한 뒤 `/SILENT`와 `/NORESTART`를 두 줄로 입력할 수 있습니다. 인수에 암호나 토큰을 넣지 마세요.

MSI는 제품 코드를 사용합니다. MSI 파일이나 등록 키를 직접 지울 필요가 없습니다. 두 방식 모두 종료 코드가 0이고 이전 앱 등록이 사라져야 설치를 계속합니다. 재부팅이 필요하거나 전환을 마치지 못하면 이전 앱과 설정 상태를 확인한 후 설치 파일을 다시 여세요.

## 설치 화면과 설정 파일

![기존 버전과 설치 폴더, 정리할 파일, 유지할 설정 파일 및 전환 동의](migration-wizard.png)

설치 화면에서 기존 앱과 대상 버전, 설치 폴더, 정리 방식 및 보존할 설정을 확인하고 전환에 동의해야 다음 단계로 진행합니다. 폴더는 이전 앱의 등록 경로로 고정됩니다. 외부 제거 방식에는 복원 제한 경고가 추가됩니다. 전환 후에는 새 앱의 설치 기록으로 업데이트, 복구, 재설치, 다운그레이드 여부를 판단합니다.

`settings.files`에 선언한 기존 파일은 기본적으로 유지합니다. 외부 제거 전에는 이 파일을 설치 폴더 밖에 임시로 복사하고, 제거가 실패해도 사라진 파일을 복원합니다. 제거 과정에서 내용이 바뀌거나 복원이 불가능하면 덮어쓰지 않고 오류 메시지에 복구 폴더를 표시합니다. 외부 제거 프로그램이 지우는 레지스트리, 별도 데이터 폴더, 선언하지 않은 파일은 이 백업에 포함되지 않습니다.

형식을 변경하려면 `hooks.js`에 다음과 같이 작성합니다. `ctx.previousVersion`은 이전 도구가 기록한 문자열이며 `ctx.settingsVersion`은 첫 전환에서 `null`입니다. `ctx.migration`에는 `key`, `strategy`, `displayName`, `publisher`가 들어갑니다. [설정 변환 제약](maintenance.md#설정-이전-javascript)에 따라 입력은 UTF-8 합계 4 MiB까지이며, 출력 경로에는 새 패키지의 기본 파일이 필요합니다.

~~~js
function migrateSettings(ctx) {
  if (ctx.operation !== "migrate") return;
  const path = "config/preferences.json";
  const previous = ctx.settings[path];
  if (!previous) return;
  const prefs = JSON.parse(previous);
  if (prefs.schema === 2) return;
  prefs.schema = 2;
  writeFile(path, JSON.stringify(prefs, null, 2));
}
~~~

## CLI와 자동화

PowerShell 7에서 다음처럼 기존 앱을 읽고 새 프로젝트에 규칙을 추가할 수 있습니다. 이 예시는 프로젝트의 `migrations`와 `settings.files` 배열을 교체합니다. 기존 규칙이 있다면 `rsi --json get`으로 먼저 읽어 함께 전달하세요.

~~~powershell
$legacy = rsi --json legacy MyApp_is1 --strategy cleanup --executable bin/MyApp.exe | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw '기존 설치 조회 실패' }
$legacy.rule.files = @('bin/MyApp.exe', 'obsolete.dll', 'unins000.exe', 'unins000.dat')
@{
    migrations = @($legacy.rule)
    settings = @{ files = @('config/preferences.json') }
} | ConvertTo-Json -Depth 8 | rsi apply .\demo
rsi validate .\demo
rsi --json plan .\demo
rsi build .\demo --both
~~~

외부 제거용 규칙은 `rsi --json legacy MyApp_is1 --strategy uninstall` 또는 `rsi --json legacy '{이전 제품 GUID}' --strategy msi`로 읽습니다. `uninstall`의 `args` 배열에 필요한 인수를 넣으세요. `legacy` 응답 중 `rule`만 프로젝트에 저장합니다.

`plan` 결과가 `action = migrate`이면 `requires_migration_consent`가 참입니다. `detection.migration`에서 적용 규칙과 버전, 경로를 확인하고 외부 제거 시 `detection.warning`도 확인하세요. 승인한 작업에만 아래 명령 중 하나를 사용합니다.

~~~powershell
rsi install .\setup.exe --silent --mode migrate --accept-migration
rsi install .\setup.msi --silent --mode migrate --accept-migration
~~~

`--accept-migration`만으로 EULA나 소스 빌드에 동의한 것으로 처리하지 않습니다. 외부 EXE가 별도 창을 표시한다면 해당 도구의 무인 제거 인수도 설정해야 합니다. 앱 자동 업데이트용 `--autoupdate`와 직접 실행한 `msiexec /qn`은 전환 동의를 대신할 수 없습니다.

## 감지 조건과 제한

- 현재 사용자 범위의 설치와 일반 사용자 세션을 지원합니다. 전체 컴퓨터용 설치, 임의 폴더 탐색, 등록 정보가 없는 휴대용 앱은 지원하지 않습니다. 전환 규칙이 있는 사용자용 MSI는 [공통 엔진](msi.md)을 사용합니다. 이후 배포에서도 공통 엔진을 유지하세요. MSI 프로젝트에서 전환 규칙을 모두 삭제하면 다른 공통 엔진 기능이 없을 때 네이티브 방식으로 바뀔 수 있습니다.
- 정확한 등록 키 또는 ProductCode, 제품명, 게시자, 로컬 전용 설치 폴더(`InstallLocation`)가 필요합니다. EXE 설치는 제거 명령 등록도 필요합니다. EXE 파일은 서명한 규칙의 SHA-256과 일치해야 합니다.
- 기존 버전을 비워 두면 버전 문자열만 비교에서 제외합니다. 실행 파일이 다르면 버전별 규칙으로 구분하세요. 프로젝트당 최대 32개 규칙을 지원합니다. 여러 앱이나 규칙이 동시에 일치하거나 등록 정보와 조건이 다르면 전환을 중단합니다.
- 기존 RS Installer 제품은 같은 앱 ID와 서명자를 유지해 일반 유지 관리로 배포하세요. 전환 규칙을 기존 RS Installer 설치의 서명자나 관리 방식 변경에 사용할 수 없습니다.
