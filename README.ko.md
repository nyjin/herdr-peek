# peek

[English](README.md) | **한국어**

herdr pane에 보이는 경로를 선택하면, peek이 그 파일을 옆 pane에 웹 페이지처럼 렌더링해 보여 줍니다. 표와 그림이
들어간 Markdown, 가리킨 줄로 이동한 소스 코드, 이미지와 HTML 페이지를 Kitty 그래픽으로 pane의 원래 해상도 그대로
그립니다.

![에이전트가 출력한 경로를 선택하면 옆 pane에 렌더링된 파일이 열립니다](docs/assets/readme/select-to-open.gif)

peek은 파일을 고치지 않고, 페이지의 스크립트를 실행하지 않으며, 클립보드에서 읽은 내용을 저장하지 않습니다.

## 왜 peek인가

코딩 에이전트는 하루 종일 경로를 출력합니다. "가이드를 `docs/getting-started.md`에 썼습니다", "수정한 곳은
`app/server.py:35`입니다" 같은 식입니다. 그 파일을 읽으려면 대화에서 벗어나야 합니다. 편집기를 열거나, 날것의
Markdown을 `cat`으로 보거나, 파일 트리에서 찾아야 합니다.

peek을 쓰면 에이전트가 출력한 경로를 그 자리에서 선택하면 됩니다. 파일이 대화 옆에 렌더링되어 열리고, 에이전트가
파일을 계속 고치는 동안 최신 내용을 보여 줍니다. 따로 설치할 것도 없습니다. macOS에 들어 있는 WebKit이 페이지를
그리고(Linux에서는 headless Chrome), glow, bat, Python 같은 도구는 필요 없습니다.

## 기능

- **선택해서 열기.** 아무 pane에서나(Claude Code, 셸, 로그) 경로를 드래그하거나 더블클릭하면 됩니다. 누를 키가
  없습니다.
- **링크 Ctrl+클릭.** 프로그램이 출력한 하이퍼링크는 peek에서, 웹 주소는 브라우저에서 열립니다.
- **날것이 아니라 렌더링된 화면.** 표, 체크리스트, 각주, 그림이 들어간 Markdown, 강조 표시와 줄 번호가 붙은 소스
  코드, 이미지와 HTML 파일을 보여 줍니다.
- **그 줄로 이동.** `app/server.py:35`는 35번 줄에서 열리고 그 줄에 표시가 붙습니다.
- **파일을 따라감.** 파일이 저장되면 읽던 자리에서 페이지를 다시 그립니다.
- **찾기, 소스 보기, 확대.** `/`로 찾고(대소문자 구분, 단어 단위, 정규식), `v`로 소스를 보며, 50~200 %로 확대와
  축소를 합니다.
- **페이지 안의 링크.** 로컬 파일로 가는 링크는 같은 뷰어에서 열리고, `← Back`으로 돌아옵니다.
- **복사와 스크린샷.** 페이지의 글자를 선택하면 복사되고, `s`는 스크린샷을 저장하면서 복사합니다.
- **터미널의 색.** 페이지가 터미널의 배경색, 글자색, 링크 색을 따릅니다.
- **macOS, Linux, WSL2**(Windows Subsystem for Linux 2)에서 동작하고, SSH에서는 그 환경에서 할 수 있는 만큼 동작합니다.

## 필요한 것

- herdr 0.9.3 이상과 Kitty 그래픽을 지원하는 터미널(Ghostty, WezTerm, kitty). pane에 그림을 보이려면 herdr의
  표준 Kitty 그래픽이 필요하며, herdr 0.9.5부터 기본으로 켜져 있습니다.
- Apple silicon의 macOS, 또는 glibc 2.35 이상인 x86_64나 aarch64의 Linux(Ubuntu 22.04, Debian 12 이후)와 WSL2.
- 첫 실행에서 peek 바이너리를 내려받을 `curl`.
- Linux에서는 Chromium 계열 브라우저. 없으면 peek이 직접 내려받습니다([Linux와 WSL](#linux와-wsl) 참고).

## 설치, 업데이트, 제거

```sh
git clone https://github.com/nyjin/herdr-peek && cd herdr-peek
herdr plugin link "$PWD"
```

- **Rust가 없어도 됩니다.** 첫 실행에서 플러그인 버전의 GitHub 릴리스에 있는 내 플랫폼용 바이너리(약 7 MB)를
  내려받아 `.sha256`으로 확인하고, 플러그인 폴더의 `.release/<버전>/`에 둡니다.
- **업데이트**는 체크아웃에서 `git pull`을 하면 됩니다. 다음 실행에서 새 버전의 바이너리를 한 번 받고 예전 것은
  지웁니다. 릴리스의 Linux 바이너리는 릴리스보다 몇 분 늦게 올라옵니다. 그동안에는 남아 있던 이전 바이너리가 안내 한
  줄과 함께 실행됩니다.
- **제거**는 `herdr plugin uninstall nyjin.peek` 뒤에 체크아웃 폴더를 지우면 됩니다. peek이 다른 곳에 남기는 것은
  [peek이 쓰는 파일](#peek이-쓰는-파일)에 있습니다.
- **직접 빌드하려면** 체크아웃에서 `cargo build --release`를 실행합니다. 체크아웃에 빌드가 있으면 릴리스 바이너리보다
  그것을 먼저 씁니다.

## 빠른 시작

1. 화면에 경로를 띄웁니다. 에이전트에게 문서를 쓰게 하거나, 셸 pane에서 `ls docs/*.md`를 실행합니다.
2. 경로를 드래그하거나 더블클릭합니다. peek이 포커스를 가져가지 않고 오른쪽 pane에 파일을 엽니다.
3. 휠이나 `j`, `k`로 스크롤하고, `/`로 찾고, `v`로 소스를 봅니다.
4. `q`로 뷰어를 닫습니다.

## 파일 열기

### 경로 선택하기

지금 탭의 아무 pane에서나 경로를 드래그하거나 더블클릭합니다. 선택한 pane 옆에 열립니다.

- 선택한 글자에 `/`나 파일 확장자나 `:줄번호`가 있어야 합니다. 그래서 그냥 단어(`peek`, `LICENSE`)를 선택하면 아무것도
  열지 않습니다.
- 줄인 경로(`docs/a.md`, `…/deep/a.md`, `a.md`)는 pane의 작업 폴더, git 체크아웃, Claude 세션의 scratchpad와
  대화 기록에서 찾습니다. 하나면 바로 열고, 여럿이면 번호 목록을 보여 주고, 없으면 herdr 알림을 띄웁니다.
- 경로 바로 뒤에 붙은 조사는 무시합니다. `kitty.rs:58에`를 선택해도 58번 줄이 열립니다. 한글 폴더와 파일 이름은
  선택한 그대로 엽니다.
- herdr 액션 `peek: select to open on/off`로 끄고 켭니다.

### 왜 클립보드로 동작하나

herdr는 일반 텍스트로 출력된 경로를 클릭할 수 있게 해 주지 않고, 글자를 선택해도 플러그인에 알려 주지 않습니다.
대신 마우스로 선택한 글자를 모두 시스템 클립보드에 복사합니다(`copy_on_select`, 기본으로 켜져 있음). peek은 이
복사를 신호로 씁니다. 복사된 글자가 지금 탭의 pane 화면에 있고 파일을 가리키면, 그 pane 옆에 엽니다.

그래서 에이전트가 출력하는 내용은 그대로이고, herdr와 셸 사이에 끼어드는 것도 없으며, 선택만 하면 됩니다. 그 대신
다음과 같은 점이 따릅니다.

- 복사하려고 경로를 선택해도 열립니다(포커스는 가져가지 않습니다). 방해가 되면 선택해서 열기를 끄세요.
- 같은 글자를 연달아 두 번 선택하면 한 번만 열립니다. herdr는 클립보드에 이미 있는 글자를 다시 복사하지 않습니다.
- 프로그램이 두 줄로 나눠 출력한 경로는 한 줄에 있는 부분(파일 이름 등)을 선택해야 열립니다.
- `copy_on_select`가 켜져 있어야 합니다. SSH로 붙은 herdr 클라이언트는 자기 컴퓨터의 클립보드에 복사하므로 peek이
  볼 수 없습니다.

복사된 글자는 메모리에서만 확인하고 저장하지 않습니다. `~/.local/state/peek/watch.log`에는 연 파일만 남습니다.
일반 텍스트 경로를 클릭할 수 있게 해 달라는 요청은 [herdr discussion #609](https://github.com/herdrdev/herdr/discussions/609)에
있습니다.

### 링크 Ctrl+클릭

![파일:줄 하이퍼링크를 Ctrl+클릭하면 그 줄에서 소스가 열립니다](docs/assets/readme/ctrl-click.gif)

herdr는 **Control**을 누른 채 클릭할 때만(macOS에서도) 클릭을 플러그인에 넘기고, 다음 두 가지 글자에서만 넘깁니다.

- 프로그램이 출력한 하이퍼링크(OSC 8, 터미널 하이퍼링크). 대상이 무엇이든(`file:///Users/me/a.md`, `docs/a.md`, `src/app.rs:42`)
  peek에서 열립니다.
- 일반 텍스트로 출력된 웹 주소(`http://`, `https://`). GitHub 풀 리퀘스트, Jira, Confluence를 포함해 브라우저에서
  열립니다.

일반 텍스트로 출력된 경로는 클릭할 수 없으니 선택하세요. 클릭에는 herdr의 마우스 캡처(`ui.mouse_capture`, 기본으로
켜져 있음)도 필요합니다.

### 보여 주는 방식

| 여는 것 | 보여 주는 모습 |
|---|---|
| `.md`, `.markdown` 파일 | 렌더링된 Markdown(표, 체크리스트, 각주, 그림). `v`로 소스 보기 |
| 소스 파일(`.py` `.ts` `.rs` `.java` `.kt` `.go` …). 끝에 `:줄번호`가 있으면 그 줄에 표시 | 강조 표시와 줄 번호가 붙은 소스 |
| 이미지(`.png` `.jpg` `.gif` `.webp` `.svg`)나 `.html` 파일 | 이미지, 또는 자체 스타일이 적용된 페이지 |

- 선택하거나 클릭한 pane마다 뷰어가 하나씩 붙습니다.
- 페이지 스크립트는 실행하지 않습니다. Markdown 안의 HTML은 보이기만 하고 동작하지 않으며, HTML 파일은 스타일시트를
  유지하되 스크립트는 꺼 둡니다. 원격 이미지는 불러옵니다. Mermaid와 수식은 코드로 보입니다.

## 뷰어에서 읽기

### 파일을 따라갑니다

![에이전트가 파일을 저장하자 새 절이 페이지에 나타납니다](docs/assets/readme/follows-saves.gif)

보고 있는 파일이 저장되면(에이전트가 저장하든 직접 저장하든) 읽던 자리에서 페이지를 다시 그립니다.

### 찾기와 소스 보기

![단어를 찾아 결과를 차례로 넘긴 뒤 소스 보기로 바꿉니다](docs/assets/readme/find-and-source.gif)

`/`를 누르면 찾기 줄이 열립니다. 글자를 입력하고, `Enter`나 `↓`로 다음 결과, `Shift-Enter`나 `↑`로 이전 결과로
가고, `Esc`로 닫습니다. `Alt-c`는 대소문자 구분, `Alt-w`는 단어 단위, `Alt-r`는 정규식입니다. `v`는 렌더링된 페이지와
소스를 오갑니다.

### 페이지 안의 링크

![링크를 따라 다른 문서로 갔다가 돌아옵니다](docs/assets/readme/links-and-back.gif)

링크에 마우스를 올리면 맨 아래 줄에 어디로 가는지 보입니다. 로컬 파일은 같은 뷰어에서, 웹 주소는 브라우저에서
열리고, `#앵커`는 그 위치로 스크롤합니다. `← Back`(또는 `h`)으로 돌아옵니다.

### 복사와 스크린샷

![글자를 선택하면 복사되고, s는 스크린샷을 저장하면서 복사합니다](docs/assets/readme/copy-and-screenshot.gif)

페이지를 드래그하거나 단어를 더블클릭하고 버튼을 놓으면, 페이지에 보이는 그대로 복사됩니다(소스 보기에서는 줄 번호
없이 파일의 줄 그대로). `s`는 pane의 스크린샷을 저장하고 그림으로 복사합니다. 선택은 `Esc`, 클릭, 다른 페이지로
이동하기 전까지 남아 있습니다.

### 위쪽 바와 키

![위쪽 바에 마우스를 올리면 항목 이름이 보이고, More에 확대와 스크린샷이 있습니다](docs/assets/readme/top-bar.gif)

맨 위 줄에는 문서 이름, `⟳ Reload`, `⌕ Find`, `</> Source`, `↗ Browser`, `… More`(확대, 스크린샷, 닫기)가 있습니다.
항목에 마우스를 올리면 이름과 키가 보입니다. 좁은 pane에서는 글자 없이 기호만 보입니다.

| 키 | 하는 일 |
|---|---|
| `j` `k` `↑` `↓`, 휠 | 몇 줄씩 스크롤 |
| `space` `b` `PgDn` `PgUp` | 한 화면씩 스크롤 |
| `g` `G` | 맨 위, 맨 아래 |
| `/` | 찾기 |
| `v` | 렌더링 ↔ 소스 |
| `r` | 다시 읽기 |
| `+` `-` `0` | 확대, 축소, 원래대로(50~200 %, 기억함) |
| `s` | 스크린샷 저장과 복사 |
| `o` | 문서를 브라우저에서 열기 |
| `h` `Backspace` | 뒤로 |
| `q` | 뷰어 닫기 |

모든 명령은 herdr 액션으로도 있습니다(`peek: reload`, `peek: zoom in` …). 키에 묶으려면
`~/.config/herdr/config.toml`에 다음을 넣습니다.

```toml
[[keys.command]]
key = "prefix+v"
type = "plugin_action"
command = "nyjin.peek:toggle-view"
```

## 색과 글꼴

페이지는 터미널의 색을 따릅니다. 배경, 글자, 링크, 찾기 표시, 그리고 소스 강조 표시에 터미널의 16색을 씁니다.
Ghostty에서는 코드에 Ghostty의 `font-family`를 씁니다. 터미널 테마나 시스템의 밝기 설정을 바꿨다면 `r`을 누르세요.
터미널이 답하지 않으면 Catppuccin Mocha나 Latte를 씁니다.

## Linux와 WSL

- **Chrome이 페이지를 그립니다.** `$PEEK_CHROME`을 먼저 쓰고, 없으면 `PATH`에 있는 Chromium 계열 브라우저(Chrome,
  Chromium, Edge, Brave)를 peek 전용 프로필로 headless로 띄웁니다. 쓰던 브라우저의 프로필과 창은 건드리지 않습니다.
- **브라우저가 없으면** 첫 뷰어가 Chrome for Testing에서 `chrome-headless-shell`(약 130 MB, 풀면 280 MB)을
  `~/.cache/peek/chrome`에 내려받습니다. pane에 진행 막대가 보이고, 이후로는 최신 버전을 유지합니다. `peek chrome`은
  peek이 쓸 Chrome을 알려 주고, 없으면 내려받습니다.
- **최소 설치 시스템:** Chrome에 `libnss3` 같은 라이브러리가 없으면, peek이 빠진 것과 설치할 `apt-get` 명령을
  알려 줍니다. 한글, 중국어, 일본어를 보려면 CJK(한중일) 글꼴 `fonts-noto-cjk`가 필요합니다.
- **WSL:** WezTerm처럼 Kitty 그래픽을 지원하는 터미널을 쓰세요. Windows Terminal에서는 그림이 보이지 않습니다.
  클립보드, 다크 모드, 브라우저는 Windows의 것을 씁니다.
- **X11과 Wayland:** 뷰어에서 복사한 내용은 클립보드 관리자가 붙잡지 않는 한 뷰어가 떠 있는 동안만 남습니다.
  Wayland에서는 data-control 프로토콜을 지원하는 컴포지터가 필요하고, 없으면 XWayland를 씁니다.

## SSH나 콘솔에서

herdr 서버가 SSH 너머에서 돌거나, 화면이 없는 Linux 컴퓨터에서 돌면, 그 컴퓨터의 클립보드와 브라우저는 내 것이
아닙니다.

- **선택해서 열기가 없습니다.** 그 액션을 실행하면 여기서는 쓸 수 없다고 알려 줍니다.
- **복사한 글자**는 OSC 52로 내 터미널에 갑니다(약 75 KB까지).
- **스크린샷**은 저장만 하고 복사하지 않습니다.
- **웹 주소**는 herdr 알림으로 보여 주니, 내 컴퓨터에서 여세요.

어느 경우인지는 herdr 서버가 시작할 때의 환경으로 정합니다. 데스크톱에서 시작해 나중에 SSH로 붙은 서버는 로컬로
봅니다. `PEEK_ACCESS=local|wsl|ssh|console`로 바꿀 수 있습니다.

## 한계

- 폴더는 아직 열지 않습니다.
- Mermaid 다이어그램과 수식은 코드로 보입니다.
- 선택해서 열기의 한계는 [왜 클립보드로 동작하나](#왜-클립보드로-동작하나)에 있습니다.
- 답하지 않는 브라우저는 7일 동안 건너뜁니다. `peek chrome`으로 다시 시도합니다.
- `/tmp`는 재시작할 때 비워질 수 있으니, 남길 스크린샷은 복사해 두세요.

## 문제 해결

먼저 로그를 보세요. 뷰어는 `/tmp/peek-<uid>/<project>/<session>/`의 `viewer.log`, 선택해서 열기는
`~/.local/state/peek/watch.log`입니다.

<details>
<summary><b>경로를 선택해도 아무것도 열리지 않습니다</b></summary>

- 경로가 지금 탭의 pane 화면에 있고, `/`나 확장자나 `:줄번호`를 포함해야 합니다.
- herdr 설정에서 `copy_on_select`가 켜져 있고, 선택해서 열기도 켜져 있어야 합니다(액션
  `peek: select to open on/off`가 상태를 알려 줍니다).
- `watch.log`로 감시 프로그램이 도는지와 무엇을 열었는지 알 수 있습니다. SSH에서는 선택해서 열기를 쓸 수 없습니다.
</details>

<details>
<summary><b>뷰어는 열리는데 그림이 안 보입니다</b></summary>

터미널이 Kitty 그래픽(Ghostty, WezTerm, kitty)을, herdr가 표준 Kitty 그래픽(0.9.5부터 기본으로 켜짐)을 지원해야
합니다. Windows Terminal에서는 보이지 않습니다.
</details>

<details>
<summary><b>Linux에서 Chrome을 시작하지 못했다고 나옵니다</b></summary>

`peek chrome`을 실행하세요. peek이 시도하는 브라우저와 빠진 라이브러리, 그것을 설치할 `apt-get` 명령을 알려 주고,
브라우저가 없으면 내려받습니다.
</details>

## peek이 쓰는 파일

```text
/tmp/peek-<uid>/<project>/<session>/      본인만 접근(0700). <session>은 pane의 Claude 세션, 없으면 pane-<id>
  screenshots/<time>-<document>.png       스크린샷
  browser/, pages/                        브라우저에 넘긴 페이지와 뷰어가 불러온 페이지
  viewer.log                              마지막 뷰어 실행의 시간 기록과 오류
~/.local/state/peek/                      뷰어마다 보여 주는 파일, 확대 비율, 선택해서 열기 설정, watch.log
~/.cache/peek/chrome/                     Linux: peek 전용 chrome-headless-shell
<플러그인 폴더>/.release/<버전>/peek        릴리스 바이너리
```

## 0.6.x에서 올라올 때

0.6.x까지 peek은 토큰(`peek auth github`)으로 GitHub API를 불러 풀 리퀘스트를 가져오고 캐시에 보관했습니다. 이제
풀 리퀘스트 주소는 브라우저에서 열리고 `peek auth`는 없어졌습니다. 예전 버전이 남긴 것은 다음으로 지웁니다.

```sh
while security delete-generic-password -s peek >/dev/null 2>&1; do :; done   # 키체인에 저장한 토큰
rm -rf ~/.cache/peek/links                                                     # 가져온 페이지
```

peek은 2026-11-17까지 [nyjin/herdr-skills](https://github.com/nyjin/herdr-skills)에 있었고, 거기서 0.3.0까지는
glow-preview라는 이름이었습니다. 그것은 `herdr plugin uninstall nyjin.glow-preview`로 지웁니다.

## 기여

`cargo test`가 검사를 돌리고, `scripts/test-linux.sh`가 같은 검사를 Linux 컨테이너에서 돌립니다. 코드 구성과 릴리스
방식은 [`CLAUDE.md`](CLAUDE.md)에, 설계는 [`docs/superpowers/specs/`](docs/superpowers/specs/)에 있습니다.

## 라이선스

[Apache License 2.0](LICENSE)
