# 페리스 테마와 시작 일러스트

새 EXE 프로젝트는 주황색 페리스 테마로 시작합니다. 꽃게 후드를 쓰고 소포를 든 꼬마 페리스가 설치 첫 화면에서 손을 흔듭니다. 그림은 설치 파일에 포함되므로 인터넷 연결이나 별도의 이미지 파일이 필요 없습니다.

![기본 사이드바에서 소포를 든 꼬마 페리스와 설치 안내](welcome.png)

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
