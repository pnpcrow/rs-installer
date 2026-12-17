# 기존 앱 감지와 설정 유지

0.3.0 이상으로 만든 설치 EXE를 실행하거나 `rsi install <설치 파일>`을 호출하면 설치된 앱과 패키지의 버전을 비교합니다. EXE는 설치 폴더의 영수증과 서명 인증서를 대조합니다. MSI는 Windows Installer에 등록된 앱 ID·범위별 제품과 캐시된 MSI의 서명자를 확인합니다. 다른 제품이나 서명자를 같은 앱으로 처리하지 않습니다.

| 설치된 버전과 패키지 비교 | 가능한 작업 | 처리 |
| --- | --- | --- |
| 설치 기록 없음 | `install` | 프로젝트의 기본 모듈과 기본 설정을 설치합니다. |
| 설치된 버전이 더 낮음 | `update` | 새 패키지로 교체하고 설정을 이어받습니다. EXE에는 마이그레이션 규칙을 추가할 수 있습니다. |
| 같은 버전 | `repair` 또는 `reinstall` | 기본값은 누락된 항목만 채우는 리페어입니다. 재설치는 설정을 남기고 프로그램 파일을 새로 설치합니다. |
| 설치된 버전이 더 높음 | `rollback` | 현재 설정을 유지하고 이전 패키지의 프로그램 파일로 교체합니다. 경고에 동의해야 진행합니다. |

![같은 버전에서 복구와 재설치 선택](repair.png)

**롤백은 앱 버전만 되돌립니다.** 마이그레이션 전의 설정 내용을 저장하거나 복원하지 않습니다. 현재 설정을 이전 버전에서 읽지 못할 수 있으므로 별도 백업을 권장합니다. 작업 도중 오류가 발생해 파일 변경을 취소하는 동작과는 구분하세요.

![롤백 전 설정 호환성 경고](rollback.png)

## 설정 파일과 레지스트리 지정

Studio의 **프로젝트 → 설정 유지**에 설치 폴더 기준 파일 경로를 한 줄에 하나씩 입력합니다. **Windows 설정**에서 유지할 레지스트리 값에도 보존 옵션을 선택합니다. 같은 위치에 기본값을 제공해야 파일이나 값이 사라졌을 때 다시 만들 수 있습니다.

![Studio 설정 유지 편집기](settings.png)

```json
{
  "settings": { "files": ["config/preferences.json", "app.ini"] },
  "registry": [
    { "key": "Software\\Example\\Notes", "name": "Theme", "value": "light", "preserve": true },
    { "key": "Software\\Example\\Notes", "name": "Version", "value": "{version}" }
  ]
}
```

- 파일 확장자만으로 설정 여부를 추정하지 않습니다. 사용자가 수정할 기본 설정은 명시적으로 지정하세요. 다른 파일과 출력 경로를 공유하지 마세요.
- EXE는 로컬·OTA 모듈 또는 JS에서 만든 기본 파일을 사용할 수 있습니다. 새 패키지가 제공하지 않는 설정은 남겨 두며, 리페어는 설치 기록에 기본 파일이 있는 항목만 복구합니다. 직접 추가한 파일은 관리하지 않습니다.
- MSI는 기본 설정 파일을 패키지에 포함해야 합니다. 설정은 항상 설치하는 구성 요소입니다. 기존 설정을 보호할 수 있도록 모든 배포 버전에서 경로와 레지스트리 선언을 유지하세요. 기존 보호 항목이 빠지거나 위치가 바뀌는 전환은 CLI가 중단합니다.
- 리페어는 기존 프로그램 파일의 내용이 달라졌어도 유지합니다. 손상된 파일 교체나 모듈 선택 변경에는 재설치를 사용하세요. EXE 재설치·롤백은 새 파일을 먼저 준비한 뒤 기존 관리 파일을 임시 보관하고 새 파일을 배치합니다. 대체할 파일이 없는 사용자 수정본은 남깁니다. MSI는 Windows Installer의 기능별 재설치를 사용합니다.
- **명시적인 제거**는 별도 작업입니다. EXE는 보존 대상으로 지정한 설정을 남깁니다. Windows Installer는 MSI가 관리하던 설정도 삭제할 수 있습니다. 재설치나 롤백 대신 수동으로 먼저 제거하지 마세요.

## 업데이트 전용 JavaScript

다음 예시는 첫 버전의 `theme` 값을 새 버전의 `palette`로 이전합니다. 다른 키는 유지합니다. 롤백 후 다시 업데이트하면 이미 변환된 데이터가 들어올 수 있으므로 설정의 형식을 먼저 확인합니다.

```js
function migrateSettings(ctx) {
  const path = "config/preferences.json";
  const text = ctx.settings[path];
  if (!text) return;
  const prefs = JSON.parse(text);
  if (prefs.schema === 2 || !Object.hasOwn(prefs, "theme")) return;
  prefs.palette = prefs.theme;
  delete prefs.theme;
  prefs.schema = 2;
  writeFile(path, JSON.stringify(prefs, null, 2));
}
```

이 훅은 EXE 업데이트에서 `afterInstall` 후 한 번 호출됩니다. `ctx.previousVersion`은 설치된 앱 버전입니다. `ctx.settingsVersion`은 마지막으로 신규 설치하거나 업데이트한 패키지의 버전이며, 롤백과 재설치는 그 값을 유지합니다. 실제 설정 형식은 파일 내용으로 확인하세요.

`ctx.settings`에는 새 패키지에 선언되어 있고 이전에 관리했던 기존 UTF-8 설정 파일만 들어갑니다. 경로 구분자는 `/`이며 입력 합계는 최대 4 MiB입니다. `writeFile`이나 `writeIni`는 현재 설치할 기본 파일이 있는 선언 경로에만 한 번씩 쓸 수 있습니다. 변환할 필요가 없다면 쓰지 않고 반환하세요. 기존 설정을 로그로 출력하지 마세요. 변환 오류, 허용되지 않은 경로, 파일 충돌이 발생하면 작업을 중단합니다.

## CLI와 AI 자동화

```powershell
$rsi = (Resolve-Path .\target\release\rsi.exe).Path
$plan = & $rsi --json plan $package | ConvertFrom-Json
if ($LASTEXITCODE -ne 0) { throw '설치 상태를 확인할 수 없습니다.' }
$plan.detection
```

`$package`에는 신뢰할 수 있는 설치 EXE 또는 MSI 경로를 지정합니다. `action`은 기본 작업 또는 요청한 작업입니다. `detection`은 기존 버전, 가능한 작업 목록, 이전 모듈 선택, 경고를 담습니다. EXE 리페어에서는 누락된 파일 수와 다시 준비할 모듈도 확인할 수 있습니다. 실제 실행 시 다시 감지하므로 계획과 현재 상태가 달라진 경우 원하는 작업을 명시해 오작동을 방지할 수 있습니다.

| 목적 | 명령 |
| --- | --- |
| 버전에 맞게 처리. 같은 버전은 리페어, 무인 롤백은 중단 | `rsi install <패키지> --silent` |
| 신규 설치 또는 업데이트일 때만 실행 | `rsi install <패키지> --mode install --silent` 또는 `--mode update` |
| 구버전의 프로세스 종료와 업데이트 후 재실행 | [`setup.exe --autoupdate`](autoupdate.md) 또는 `rsi install <EXE> --autoupdate` |
| 리페어 | `rsi repair <패키지> --silent` |
| 같은 버전 재설치 | `rsi install <패키지> --mode reinstall --silent` |
| 경고 확인과 백업 후 승인한 롤백 | `rsi install <이전 패키지> --mode rollback --accept-rollback --silent` |

무인 롤백에는 두 플래그가 모두 필요합니다. 자동화에서는 경고를 사용자에게 표시하고 동의한 경우에만 실행하세요. 상위 버전을 서버에서 검색하지 않으므로 업데이트와 롤백에 사용할 패키지를 직접 지정합니다.

- EXE는 `--dir`이 없을 때 Windows 설치된 앱의 경로를 먼저 조회합니다. 등록을 비활성화하고 사용자 지정 폴더에 설치한 경우 `--dir`로 그 경로를 알려 주세요. 경로를 바꾸면 마법사가 재검사합니다.
- EXE는 SemVer 우선순위를 사용합니다. MSI 버전은 숫자 세 부분만 지원합니다. 같은 제품에서는 EXE와 MSI 또는 설치 범위를 바꾸지 마세요. 서로 다른 형식의 설치를 자동으로 인수하지 않습니다.
- 리페어 시 이미 설치된 모듈을 유지합니다. 누락된 소스 빌드 결과가 있다면 `--allow-build`가 필요합니다. 모듈별 파일 정보가 없는 예전 EXE 영수증은 누락 파일이 있을 때 전체 모듈을 준비할 수 있습니다. 동일 버전을 다시 빌드해 내용이 달라진 경우 원본 파일을 쓰거나 재설치하세요.
- MSI 파일을 직접 열면 Windows Installer가 실행됩니다. 작업 선택과 롤백 승인은 `rsi install`로 진행하세요. 롤백 지원 이전에 만든 MSI로는 롤백할 수 없습니다. 예전 EXE에 내장된 마법사도 자동으로 바뀌지 않습니다.

## 두 버전으로 시험하기

저장소 루트에서 `.\examples\maintenance\build.ps1`을 실행합니다. 한 프로젝트의 서명키로 `examples\maintenance\project\dist`에 1.0.0과 2.0.0 설치 EXE를 생성합니다. 설치는 사용자가 실행할 때 시작합니다.

1. 1.0.0을 설치하고 설치 폴더의 `settings.json`에서 `theme`를 `dark`로 바꿉니다.
2. `version.txt`를 지우고 같은 설치 파일에서 복구를 선택합니다. 파일이 다시 생기고 설정은 유지됩니다.
3. 2.0.0으로 업데이트하면 `palette`가 `dark`로 이전됩니다.
4. 1.0.0을 실행해 경고에 동의하면 `version.txt`는 1.0.0으로 돌아가고 `palette`는 유지됩니다.
