# 하나의 설치 파일에 여러 언어 넣기

한 프로젝트에 번역을 추가하면 EXE와 MSI에 모두 포함됩니다. 설치 마법사의 첫 화면에서 드롭다운으로 언어를 바꾸면 바로 적용됩니다. 새 설치는 시작 화면에서, 기존 설치를 감지한 경우에는 **기존 설치를 찾았습니다** 화면에서 선택합니다. 설치 단계 수는 그대로 유지됩니다.

![설치 마법사 첫 화면의 언어 드롭다운](languages.png)

## Studio에서 번역하기

1. **프로젝트 → 제품 정보 → 설치 마법사 기본 언어**에서 원문의 언어를 확인합니다. 한국어(`ko`)와 영어(`en`)를 지원합니다. 기본 언어를 바꿔도 직접 작성한 문구는 유지됩니다.
2. **다국어 → +**에서 언어 코드와 설치 화면에 표시할 이름을 입력합니다. 예를 들어 `fr-CA`와 `Français (Canada)`를 입력하고 미번역 기본 UI에 사용할 언어를 선택합니다.
3. **프로젝트 문구**에서 원문 옆에 번역을 입력합니다. **기본 UI**로 전환하면 공통 버튼과 안내, 진행 상태, 주요 오류를 편집할 수 있습니다. **미번역만**을 체크하거나 원문·번역·키를 검색해 필요한 항목을 찾습니다.
4. 한국어와 영어 사이에서는 **기본 문구 채우기**를 사용할 수 있습니다. 기본 서식과 원문이 정확히 일치하는 미번역 항목만 채웁니다. [약관](eula.md)은 배포 전에 언어별로 검토하세요.
5. **번역 미리 보기**로 선택한 언어의 설치 흐름을 확인합니다. **미리 보기**(F5)에서 첫 화면의 드롭다운을 확인한 뒤 저장하고 **EXE + MSI 빌드**를 누릅니다.

![Studio에서 원문과 번역문을 나란히 편집하는 다국어 화면](translations.png)

번역이 비어 있으면 프로젝트 문구에는 원문을, 기본 UI에는 해당 언어의 `base`(`ko` 또는 `en`) 문구를 사용합니다. Studio 편집기는 한국어로 표시됩니다. Windows 자체 대화상자, 외부 도구 출력, 기술 진단 로그는 선택한 마법사 언어와 다를 수 있습니다.

## 설치 언어를 결정하는 순서

새로 설치할 때는 다음 순서로 첫 화면의 표시 언어를 고릅니다.

1. **현재 사용자의 Windows 표시 언어**를 찾습니다. 대소문자를 구분하지 않고 비교하며, 예를 들어 `fr-CA`가 없으면 `fr`을 찾습니다.
2. 일치하는 언어가 없으면 **영어**를 찾습니다. `en`을 우선하고, 없으면 `en-GB`처럼 등록한 영어 지역판을 사용합니다. 다른 번역의 기본 UI가 영어라는 이유만으로 영어를 지원하는 것으로 간주하지 않습니다.
3. 영어도 없으면 **목록의 첫 언어**를 사용합니다. 목록에는 프로젝트 원문 언어가 먼저 나오고 추가 번역이 뒤따릅니다.

예를 들어 Windows 표시 언어가 일본어이고 설치 파일에 한국어와 영어만 있다면 영어로 시작합니다. 한국어와 프랑스어만 있고 원문이 한국어라면 한국어로 시작합니다.

**유지 관리**에서는 기존 설치 시 저장한 언어를 우선 사용합니다. 새 패키지에 그 언어가 없으면 위 순서를 따릅니다. **CLI**에서 `--language`를 지정하면 저장한 언어보다 우선하고 드롭다운은 숨겨집니다. 다국어 패키지에서 지원하지 않는 언어를 지정하면 오류를 반환합니다.

| Studio 설정 | `installer.json` 필드 | 끄면 달라지는 점 |
| --- | --- | --- |
| Windows 언어 감지 | `localization.auto_detect` | 새 설치에서는 Windows 표시 언어와 영어를 찾지 않고 목록의 첫 언어를 바로 사용 |
| 첫 화면 언어 드롭다운 | `localization.show_selector` | 자동으로 고른 언어를 유지하고 첫 화면에 언어 목록을 표시하지 않음 |

두 설정의 기본값은 모두 `true`입니다. 번역이 하나도 없으면 원문 언어로 시작하며 드롭다운은 나타나지 않습니다. 무인 설치와 [자동 업데이트](autoupdate.md)에서도 언어 선택을 요구하지 않습니다. JavaScript 훅은 `ctx.language`로 최종 언어 코드(예시 `fr-CA`)를 읽을 수 있습니다. `rsi plan`의 `language`에서도 확인할 수 있습니다.

## CLI와 JSON으로 번역하기

아래 예시는 `.\Notes` 프로젝트에 프랑스어를 추가합니다. 번역 파일은 배포할 `payload` 폴더 밖에 두세요.

```powershell
rsi language .\Notes
rsi language .\Notes --export fr --output .\fr.json
```

새 언어를 내보내면 원문(`source`)과 빈 번역 칸(`strings`)이 있는 UTF-8 JSON을 만듭니다. 기존 언어를 내보내면 작성한 번역도 포함됩니다. `name`은 표시할 언어 이름으로 바꾸고, 키를 유지한 채 `strings`에 번역을 작성하세요. `source`는 참고용이며 가져올 때 원문을 바꾸지 않습니다. 아래는 일부 항목만 번역한 파일입니다.

```json
{
  "language": "fr",
  "name": "Français",
  "base": "en",
  "strings": {
    "app.description": "Choisissez les composants à installer.",
    "step.welcome.title": "Bienvenue dans l’installation de {name}",
    "step.welcome.body": "{description}",
    "module.core.name": "Application",
    "ui.next": "Suivant",
    "ui.cancel": "Annuler"
  }
}
```

```powershell
rsi language .\Notes --import .\fr.json
rsi plan .\Notes --language fr
rsi build .\Notes --both
```

`--import`는 해당 언어의 번역 전체를 교체합니다. 기존 번역을 유지하려면 먼저 내보낸 파일을 편집하세요. 프랑스어를 프로젝트에서 제거할 때는 `rsi language .\Notes --remove fr`을 실행합니다. 변경 내용을 배포하려면 다시 빌드하세요.

| 키 | 표시할 내용 |
| --- | --- |
| `app.description` | 제품 설명. 단계의 `{description}`에 반영 |
| `step.welcome.title`, `step.welcome.body`, `step.welcome.next` | 단계의 제목, 본문, 사용자 지정 버튼. `next`가 비어 있으면 마법사 기본 버튼 사용 |
| `step.custom.1.title` | 첫 번째 사용자 지정 단계의 제목. 사용자 지정 단계끼리만 1부터 번호 부여 |
| `step.license.body` | 사용권 전문. 원본 프로젝트에 사용권 단계가 있어야 함 |
| `module.core.name`, `module.core.description` | ID가 `core`인 모듈의 이름과 설명 |
| `autoupdate.notice` | 원문에 공지가 있을 때 표시할 자동 업데이트 안내 |
| `ui.next`, `ui.rollbackWarning` 등 | 마법사 공통 문구. 전체 목록은 내보낸 파일에서 확인 |

번역에는 `{name}`, `{version}` 등의 변수를 유지하세요. 파일 경로, 명령, 모듈 ID는 번역 대상에서 제외됩니다.

- 기본 언어 외에 32개까지 등록할 수 있습니다. 표시 이름은 최대 64자입니다. 언어 코드는 영문 소문자 2~3자로 시작하고 `-` 뒤에 영숫자 2~8자씩 연결하며 전체 길이는 최대 35자입니다.
- 번역 파일과 프로젝트 JSON의 크기 제한은 각각 4 MiB입니다. 번역 문구는 항목당 64 KiB, 사용권 전문은 256 KiB까지 지원합니다. 자동 업데이트 공지는 UTF-16 코드 단위로 4,096개까지 입력할 수 있습니다.

## 실행할 때 언어 지정하기

영어를 포함한 설치 파일에서 다음 명령 중 하나를 실행합니다.

```powershell
.\setup.exe --language en
rsi install .\setup.msi --language en
```

MSI를 더블클릭하면 EXE와 같은 마법사가 열립니다. Windows Installer의 `ProductLanguage`는 빌드 시 정한 기본 언어를 유지합니다. `msiexec /qn`으로 직접 배포하면 마법사를 건너뜁니다. 두 설치 형식에서 같은 언어 지정과 검증 절차를 적용하려면 `rsi install`에 `--silent --language en`을 전달하세요. 약관이 있다면 [무인 배포 시 동의 절차](eula.md#업데이트와-무인-설치)를 먼저 확인하세요.
