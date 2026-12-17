# 설치 화면과 앱 아이콘

새 EXE 프로젝트는 주황색 페리스 테마와 Windows 기본 창을 사용합니다. 시작부터 완료까지 사이드바가 창 너비의 38%를 차지합니다. 업데이트, 복구, 재설치, 롤백 화면에도 같은 비율을 씁니다. 그림은 설치 파일에 포함되므로 설치할 때 인터넷 연결이나 별도의 이미지 파일이 필요 없습니다.

![기본 사이드바에서 소포를 든 꼬마 페리스와 설치 안내](welcome.png)

## 일러스트 옆에 설명과 버튼 배치하기

Studio 설치 EXE에 적용된 포스터 예시입니다. 단계가 바뀌어도 왼쪽 그림은 그대로 두고 오른쪽 패널의 내용만 교체합니다.

![포스터와 크롬리스 창을 적용한 Studio 설치 화면](studio-setup.png)

1. **디자인 → 전체 테마 → 포스터**를 선택합니다. 배경을 아직 지정하지 않았다면 내장 페리스 그림이 적용됩니다.
2. **본문 위치**를 오른쪽이나 왼쪽으로 정합니다. **이미지 크기 → 맞추기**, **이미지 위치 → 자동**을 쓰면 그림이 본문 반대편에 들어갑니다. 창 전체에 펼치려면 **채우기**를 선택합니다. 이때 그림 가장자리가 잘릴 수 있어 이미지 위치를 조절하면 좋습니다.
3. **배경**에서 바탕색을 고릅니다. **배경 이미지 → 없음**으로 설정하면 단색이 됩니다. **파일 선택**으로 PNG, JPEG, WebP를 불러올 수도 있습니다. 입력 한도는 12 MiB, 한 변 8,192픽셀, 전체 2,400만 화소입니다. 큰 이미지는 비율을 유지해 1,920×1,200 안에 맞춥니다.
4. Windows 제목 표시줄을 숨기려면 **창 테두리와 제목 표시줄 숨기기**를 켭니다. 이 옵션은 어떤 레이아웃에서도 사용할 수 있습니다. 설치 창 위쪽을 끌어 이동하고 오른쪽 위 버튼으로 최소화, 최대화 또는 닫기를 실행합니다.
5. **미리 보기**에서 단계별 배치를 확인한 뒤 저장하고 다시 빌드합니다.

![Studio의 포스터 설정과 미리 보기](studio-poster.png)

**시작 일러스트**는 첫 화면에만 적용됩니다. **배경 이미지**를 쓰거나 포스터를 선택하면 시작 일러스트를 따로 그리지 않습니다. 사이드바, 상단, 미니멀 레이아웃으로 돌아가 배경 이미지를 **없음**으로 바꾸면 시작 일러스트를 다시 선택할 수 있습니다.

## 설치 창 크기 고정하기

**디자인 → 전체 테마 → 창 크기 조절 및 최대화 허용**을 끄고 저장한 뒤 EXE를 다시 빌드합니다. Windows 기본 창과 크롬리스 창 모두 설치 화면이 820×540 논리 픽셀로 유지됩니다. 실제 표시 크기는 Windows 배율에 따라 달라집니다.

| 설정 | 크롬리스 창 오른쪽 위 | 가능한 동작 |
| --- | --- | --- |
| 켜기 · 기본값 | ![최소화, 최대화, 닫기](controls-resizable.png) | 이동, 크기 조절, 최소화, 최대화, 복원, 닫기 |
| 끄기 · 크기 고정 | ![최소화, 닫기](controls-fixed.png) | 이동, 최소화, 복원, 닫기 |

크롬리스 창에서는 오른쪽 아래의 **대각선 세 줄**을 끌어 창 크기를 조절합니다. 마우스를 올리면 커서가 양방향 화살표로 바뀌고 핸들이 테마 강조색으로 표시됩니다. 고정 창과 최대화한 창에서는 핸들이 사라집니다. Studio 미리 보기에서는 핸들의 위치와 모양을 확인할 수 있습니다.

| 평소 | 마우스를 올렸을 때 |
| --- | --- |
| ![크롬리스 설치 창의 크기 조절 핸들](grip.png) | ![테마 강조색으로 바뀐 크기 조절 핸들](grip-hover.png) |

고정한 창에서는 제목 표시줄을 두 번 클릭해도 최대화되지 않습니다. F11과 Alt+Enter로 전체 화면에 진입하는 동작도 차단합니다. 기존 프로젝트에 `theme.resizable`이 없으면 크기 조절이 허용됩니다. 이 설정은 Studio 편집 창과 Windows Installer의 MSI 화면에는 영향을 주지 않습니다.

## 앱 아이콘 선택하기

**프로젝트 → 제품 정보 → 앱 아이콘**에서 **PNG 또는 ICO 선택**을 누릅니다. 입력 한도는 8 MiB입니다. PNG는 한 변이 4,096픽셀 이하여야 하며 비율을 유지하면서 16~256픽셀의 일곱 크기로 변환합니다. 배경과 아이콘 모두 프로젝트 밖의 파일을 고르면 Studio가 `assets/`에 복사합니다. 선택을 해제해도 원본이나 복사본은 삭제하지 않습니다.

![제품 정보 화면에서 앱 아이콘 지정하기](project-icon.png)

**자동 선택**이 기본값입니다. 빌드할 때 로컬 모듈의 EXE에서 다음 순서로 아이콘을 찾습니다.

1. 자동 업데이트 후 재실행할 프로그램
2. 시작 메뉴 바로 가기, 바탕 화면 바로 가기의 대상 프로그램
3. 필수 모듈, 기본 선택 모듈, 나머지 모듈 순으로 처음 EXE가 있는 그룹에서 후보가 하나일 때 그 파일

후보가 모호하거나 유효한 아이콘이 없으면 주황색 꽃게와 소포를 조합한 Studio 아이콘을 사용합니다. 원격 다운로드 전용 앱에도 같은 기본값이 적용됩니다. 직접 지정한 파일이 잘못된 경우에는 오류를 표시하고 빌드를 중단합니다.

EXE는 설치 파일, 설치 창, 작업 표시줄과 Windows 설치된 앱 목록에 아이콘을 사용합니다. 앱의 원본 실행 파일은 수정하지 않습니다. MSI는 Windows 설치된 앱 목록에 아이콘을 적용합니다. MSI 파일 자체의 아이콘과 설치 화면은 Windows Installer의 기본 형태를 유지합니다.

## 배색과 일러스트 바꾸기

1. Studio에서 **디자인 → 시작**을 선택합니다. 오른쪽 **전체 테마**의 색상 원을 누르면 배색과 시작 일러스트, 모서리 반경이 적용됩니다. 현재 레이아웃과 글꼴, 단계별 문구는 유지됩니다.
2. **시작 일러스트**에서 그림만 바꿀 수 있습니다. **꼬마 페리스**는 사이드바 왼쪽 또는 상단형·미니멀의 본문 오른쪽에 나타납니다. **패키지**는 기존 사이드바의 상자 그림입니다. **없음**은 시작 화면의 그림을 숨깁니다. 이후 단계의 사이드바에는 상자 그림이 표시됩니다.
3. **미리 보기**에서 실제 크기로 확인한 다음 **저장**을 누릅니다. 설치 EXE에 반영하려면 다시 빌드합니다. MSI는 Windows Installer의 기본 화면을 사용합니다.

**기존 스타일로 돌아가려면** 상단 도구 모음의 팔레트 버튼을 눌러 Studio를 민트로 전환하고, 전체 테마에서 코발트를 선택합니다. 팔레트 버튼은 이 PC의 현재 사용자 설정만 바꿉니다. 설치 프로젝트에는 편집기 색상이 기록되지 않습니다. 예전 프로젝트에 `theme.welcome_art`가 없으면 기존 패키지 그림이 유지됩니다.

![민트 Studio와 코발트 패키지 일러스트](classic.png)

## 템플릿 목록

| CLI ID | Studio 표시 이름 | 강조색 | 배너 | 시작 일러스트 |
| --- | --- | --- | --- | --- |
| `ferris` | 페리스 | `#F74C00` | `#A52B00` | 꼬마 페리스 |
| `cobalt` | 코발트 | `#355DF3` | `#162963` | 이전 기본 패키지 |
| `mint` | 스튜디오 민트 | `#087E69` | `#093C36` | 이전 Studio 설치 패키지 |
| `forest` | 포레스트 | `#087F65` | `#12443D` | 패키지 |
| `iris` | 아이리스 | `#7847CC` | `#342663` | 패키지 |
| `sunset` | 선셋 | `#D24E2E` | `#562330` | 패키지 |
| `midnight` | 미드나잇 | `#7DD3FC` | `#0D1930` | 패키지 |
| `mono` | 모노 | `#242733` | `#D7DAE4` | 패키지 |

## CLI와 자동화

Studio와 CLI는 동일한 템플릿을 사용합니다. `rsi themes`의 각 항목은 `id`, `name`, `theme`로 구성됩니다.

```powershell
rsi themes --json
rsi init .\Notes --id com.example.notes --name Notes --theme cobalt

# 기존 배색을 유지하고 첫 화면의 그림만 교체
'{"theme":{"welcome_art":"ferris"}}' | rsi apply .\Notes

# 페리스 그림을 왼쪽에 배치하고 기본 창 테두리 숨기기
'{"theme":{"layout":"poster","chromeless":true,"backdrop":"ferris","image_fit":"contain","image_position":"auto","content_position":"right","background":"#FFFBF7"}}' | rsi apply .\Notes

# 설치 창의 크기를 고정하고 최대화와 전체 화면 전환 제한
'{"theme":{"resizable":false}}' | rsi apply .\Notes

# 프로젝트에 준비해 둔 배경과 아이콘 사용
'{"icon":"assets/notes.ico","theme":{"backdrop":"image","background_image":"assets/splash.webp"}}' | rsi apply .\Notes

# 자동 아이콘과 기본 사이드바로 복귀
'{"icon":"","theme":{"layout":"sidebar","backdrop":"none","chromeless":false,"resizable":true}}' | rsi apply .\Notes

# 템플릿의 전체 테마 설정을 복사
$mint = (rsi themes | ConvertFrom-Json) | Where-Object { $_.id -eq 'mint' }
@{theme=$mint.theme} | ConvertTo-Json -Depth 5 -Compress | rsi apply .\Notes
rsi get .\Notes /theme
```

`theme.welcome_art`에는 `ferris`, `package`, `none`을 지정합니다. URL이나 사용자 파일 경로를 불러오지 않습니다. 테마는 프로젝트에 복사되므로 편집기 업데이트로 저장해 둔 사용자 색상이 바뀌지 않습니다.

## 디자인 참고 자료

- [Rust 커뮤니티의 비공식 마스코트 Ferris](https://rust-lang.org/learn/get-started/)와 [Karen Rustad Tölva의 원본](https://www.rustacean.net/)을 살펴봤습니다. [평면 SVG](https://www.rustacean.net/assets/rustacean-flat-noshadow.svg)의 등딱지 주황색과 짙은 적갈색을 강조색과 배너에 적용했습니다.
- Rust를 사람 캐릭터로 표현한 커뮤니티 사례로 [IDEDARY의 Ferris-Chan](https://www.reddit.com/r/rust/comments/10nt0el/media_ferrischan_i_never_saw_anime_girl_for_rust/), [Vaioss의 Rust Fanart as Anime character](https://www.reddit.com/r/rust/comments/183oqwo/rust_fanart_as_anime_character/), [DrHeatSync의 Rust-tan](https://www.reddit.com/r/ProgrammerAnimemes/comments/1garqij/oc_rusttan_inktober_day_22/)을 참고했습니다.
- [《오빠는 끝!》 TV 애니메이션의 홍보용 키 비주얼](https://onimai.jp/news/20221205_01.html)에서 밝은 색감과 생동감 있는 표정을 참고했습니다. 설치용 캐릭터는 집게 모양 후드, 톱니바퀴 머리핀과 소포를 조합해 새로 생성한 일러스트입니다. 참조한 팬아트나 애니메이션 이미지는 배포 파일에 포함하지 않습니다.
