# peek

[English](README.md) | **한국어**

pane에 보이는 경로를 **선택하거나** 링크를 **Control + 클릭하면**, 그 pane 오른쪽에서 웹 페이지처럼 렌더링해 보여 주는 herdr 플러그인입니다. 선택하거나 클릭하지 않으면 아무것도 열지 않습니다.

macOS에서는 시스템의 WebKit이, Linux와 WSL에서는 headless Chrome(이미 있는 것, 없으면 peek이 내려받는 것)이 화면 밖에서 페이지를 그립니다. 그 그림을 Kitty 그래픽으로 herdr pane에 pane의 원래 해상도 그대로 보여 줍니다. glow, bat, python3 같은 CLI 도구는 필요 없습니다.

## 여는 방법

**경로 선택하기:** 아무 pane에서나(Claude Code, 셸, 로그) 경로를 드래그하거나 더블클릭합니다. herdr는 마우스로 선택한 글자를 클립보드에 복사합니다(`copy_on_select`, 기본으로 켜져 있음). peek은 클립보드를 지켜보다가, 복사된 글자가 지금 탭의 pane 화면에 있고 파일을 가리키면 그 pane 옆에 엽니다.

- 글자에 `/`, 확장자, `:줄` 중 하나가 있어야 합니다. 그래서 `peek`, `LICENSE` 같은 그냥 단어는 열리지 않습니다.
- 고른 글자 그대로는 파일이 아니면, 끝에서 최대 네 글자까지 줄여 가며 찾습니다. 그래서 경로에 붙은 조사는 걸리지 않습니다(`kitty.rs:58에서`는 58번째 줄을 엽니다). 한글 폴더와 한글 파일 이름은 고른 그대로 열립니다.
- 폴더는 (아직) 열지 않습니다.
- 감지하지 못하는 경우: 같은 글자를 연달아 고를 때(클립보드에 이미 있는 글자는 herdr가 다시 복사하지 않음), 프로그램이 두 줄로 나눠 찍은 경로(한 줄 안의 부분, 예를 들어 파일 이름만 고르면 됨), SSH로 붙은 herdr 클라이언트, `copy_on_select = false`.
- Linux의 클립보드에는 바뀐 횟수가 없어서 peek이 글자를 비교합니다. 그래서 같은 글자를 두 번 고르면 한 번만 열립니다. 그 사이에 글자가 아닌 것을 복사했어도 마찬가지입니다.
- 복사하려고 고른 경로도 열립니다. 포커스는 가져가지 않습니다. 끄고 켜려면 herdr 액션 `peek: select to open on/off`를 쓰세요.
- 복사된 글자는 메모리에서만 확인하고 저장하지 않습니다. `~/.local/state/peek/watch.log`에는 연 파일만 남습니다. 감시 프로그램(`peek watch`, herdr 서버마다 하나)은 herdr가 시작할 때나 peek이 처음 실행될 때 뜨고, 서버가 끝나면 같이 끝납니다.

**링크를 Control + 클릭하기:** herdr는 **Control**을 누른 채 클릭할 때만 클릭을 플러그인에 넘깁니다. macOS에서도 마찬가지입니다. herdr가 받는 마우스 신호로는 Command와 그냥 클릭을 구별할 수 없기 때문입니다. 넘기는 대상도 두 가지뿐입니다.

- 그냥 글자로 출력된 웹 주소(`http://`, `https://`): GitHub PR 주소를 포함해 모두(Jira, Confluence도) peek이 아니라 브라우저에서 열립니다.
- 프로그램이 출력한 하이퍼링크(OSC 8): 주소가 무엇이든 넘깁니다. `file:///Users/me/a.md`, `docs/a.md`, `src/app.rs:42` 모두 됩니다.

그냥 글자로 출력된 경로는 클릭할 수 없습니다. herdr가 그냥 글자에서는 경로를 찾지 않기 때문입니다([herdr discussion #609](https://github.com/herdrdev/herdr/discussions/609)에 요청이 올라와 있습니다). 그런 경로는 선택해서 여세요. 클릭하려면 herdr의 마우스 캡처(`ui.mouse_capture`, 기본으로 켜져 있음)도 켜져 있어야 합니다.

| 열리는 것 | 보이는 모습 |
|---|---|
| `.md`·`.markdown` 경로 | 렌더링한 마크다운(표, 체크리스트, 각주, 이미지). `v`로 원문 전환 |
| 소스 경로(`.py` `.java` `.kt` `.ts` `.rs` …). 끝에 `:줄`이 있으면 그 줄로 이동해 표시 | 줄 번호가 붙은 문법 강조 소스 |
| 이미지(`.png` `.jpg` `.gif` `.webp` `.svg`)나 `.html` 파일 | 이미지, 또는 자체 스타일을 그대로 적용한 페이지 |

- 줄여 쓴 경로(`docs/a.md`, `…/deep/a.md`, `a.md`)는 네 곳에서 한꺼번에 찾습니다. pane의 작업 폴더, 세션 scratchpad, 세션 기록(transcript), git 저장소입니다. 하나면 바로 열고, 여럿이면 번호 목록을 보여 주고, 없으면 herdr 알림을 띄웁니다.
- 뷰어는 선택하거나 클릭한 pane마다 하나이고, 포커스를 가져가지 않고 열립니다. 보고 있는 파일을 지켜보다가 Claude나 사용자가 저장하면 읽던 위치 그대로 다시 그립니다.
- 페이지 스크립트는 실행하지 않습니다. 마크다운 안의 HTML은 보이기만 하고 동작하지 않습니다. HTML 파일은 자체 스타일시트를 쓰되 스크립트는 꺼져 있습니다. 원격 이미지는 불러옵니다. mermaid와 수식은 코드로 보입니다.

## 키와 상단 막대

뷰어 맨 윗줄은 막대입니다. 문서 이름, 그리고 `⟳ Reload`, `⌕ Find`, `</> Source`(원문을 보는 동안은 `◉ View`. 누를 때마다 둘이 바뀜), `↗ Browser`, `… More`가 있습니다. `… More`를 누르면 이 줄이 `−` 100% `+` `Reset` `⎙ Screenshot` `✕`로 바뀝니다. 링크를 따라 다른 파일로 가면 맨 앞에 `← Back`이 생기고, 더 돌아갈 곳이 없어질 때까지 남아 있습니다. 항목에 마우스를 올리면 이름과 키가 보이고, 클릭하면 실행됩니다. pane이 좁으면 글자 없이 기호만 보입니다.

`/`나 `⌕`를 누르면 막대 자리에 찾기 줄이 열립니다. 캐럿이 있는 입력칸, `Aa`(대소문자 구분), `ab`(단어 단위), `.*`(정규식), 위치(`3/12`), `↑` `↓` `✕`가 있습니다. 찾기 줄이 열려 있는 동안 입력은 편집기처럼 입력칸으로 갑니다. `Enter`나 `↓`는 다음, `Shift-Enter`나 `↑`는 이전, `Esc`나 `✕`는 닫기이고, PgUp/PgDn과 휠로는 그대로 스크롤됩니다. `Alt-c`, `Alt-w`, `Alt-r`로 옵션을 바꿉니다. 단어 단위와 정규식은 함께 켜지지 않고(하나를 켜면 다른 하나가 꺼짐), 대소문자 구분은 둘 다와 함께 쓸 수 있습니다.

| 키 | 하는 일 |
|---|---|
| `j` `k` ↑ ↓, 휠 | 몇 줄 스크롤 |
| `space` `b` PgDn PgUp | 한 화면 스크롤 |
| `g` `G` | 처음, 끝 |
| `/` | 찾기(위 설명) |
| `r` | 다시 읽기 |
| `v` | 렌더링 ↔ 원문 |
| `+` `-` `0` | 확대, 축소, 원래대로(50~200 %, 기억함) |
| `s` | 지금 화면 스크린샷. 그림을 복사할 수 있는 곳이면(SSH는 아님) 클립보드에도 복사하고, 저장한 경로를 아래쪽 토스트로 알려 줌 |
| `o` | 브라우저로 열기(문서를 이미지까지 포함한 페이지로) |
| 링크 클릭 | 버튼을 뗄 때: 로컬 파일은 여기서 열고, 웹 주소는 브라우저로, `#앵커`는 그 위치로 스크롤 |
| `h` Backspace | 뒤로 |
| `q` | 뷰어 닫기 |

모든 명령은 herdr 액션(`peek: reload`, `peek: zoom in` …)으로도 있어서 Claude pane에서도 쓸 수 있습니다. 키에 묶으려면 `~/.config/herdr/config.toml`에 다음을 넣으세요(`herdr config check`를 통과하는 형식입니다).

```toml
[[keys.command]]
key = "prefix+v"
type = "plugin_action"
command = "nyjin.peek:toggle-view"
```

### 선택과 복사

- 페이지에서 **드래그**하면 글자가 선택되고, **더블클릭**하면 단어 하나가 선택됩니다(한글 단어도 됩니다). **버튼을 떼면** 화면에 보이는 그대로의 글자가 복사됩니다. 원문 보기에서는 줄 번호 없이 파일의 줄 그대로 복사됩니다. 아래쪽 토스트가 "Copied to clipboard"라고 알려 줍니다. 클립보드에 닿을 수 없는 곳에서는 `✕ Copying is not available here`라고 알려 줍니다.
- 선택은 herdr의 선택 색으로 칠해지고, **`Esc`**를 누르거나 클릭하거나 다른 페이지를 열 때까지 남아 있습니다. 확대·축소나 pane 크기를 바꿔도 그대로입니다.
- **링크에 마우스를 올리면** 어디로 가는지가 맨 아래 줄에 보이고, 그 줄을 클릭하면 그 링크를 엽니다. 링크는 버튼을 뗄 때 열리므로, 링크 위에서 시작한 드래그는 링크를 열지 않고 글자를 선택합니다.
- 뷰어에서 복사한 글자로는 선택해서 열기가 아무것도 열지 않습니다.

## 색과 글꼴

페이지는 터미널의 색을 씁니다. 배경, 글자, 링크, 찾기 표시, 그리고 소스 강조도 터미널의 16색으로 칠합니다(peek이 터미널에 묻고, herdr가 바깥 터미널의 색으로 답합니다). Ghostty에서는 코드와 소스 글자에 Ghostty의 `font-family`를 쓰고, 본문은 peek의 글꼴을 그대로 씁니다. 둘 다 뷰어가 뜰 때와 `r`(Reload)을 누를 때 읽습니다. 터미널 테마나 시스템 외관을 바꾼 뒤에는 `r`을 누르세요. 터미널이 답하지 않으면 Catppuccin Mocha나 Latte를 씁니다.

## 이전 버전에서

0.6.x까지 peek은 GitHub PR을 GitHub API로 받아 뷰어에 보여 주었습니다. 그러려면 토큰(`peek auth github`)이 필요했고, 받아 온 페이지는 캐시에 남겼습니다. 이제 PR 주소도 다른 웹 주소처럼 브라우저에서 열리고 `peek auth`는 없어졌습니다. peek은 토큰과 캐시를 더 이상 읽거나 쓰지 않습니다. 이전 버전이 남긴 것은 직접 지우세요.

```sh
while security delete-generic-password -s peek >/dev/null 2>&1; do :; done   # 키체인에 저장한 토큰 전부
rm -rf ~/.cache/peek/links                 # 받아 온 페이지
```

## 파일이 놓이는 곳

```
/tmp/peek-<uid>/<project>/<session>/      다른 사용자는 읽을 수 없음(0700). <session>은 그 pane의 Claude 세션, 없으면 pane-<id>
  screenshots/<YYYYMMDD-HHMMSS>-<문서>[-L<줄>].png
  browser/<문서>.html                     브라우저로 넘긴 페이지
  pages/                                  뷰어가 불러오는 페이지
  viewer.log                              마지막 뷰어 실행의 시간 기록과 오류
~/.local/state/peek/                      뷰어마다 보여 줄 것, 확대 배율, 선택해서 열기 설정, watch.log
~/.cache/peek/chrome/                     Linux: peek 전용 chrome-headless-shell과 skip.json
<플러그인 폴더>/.release/<버전>/peek       bin/peek이 받아 둔 릴리스 바이너리
```

`/tmp`는 재시작할 때 비워질 수 있습니다. 남겨 둘 스크린샷은 다른 곳으로 옮기세요.

## 설치 / 제거

```sh
git clone https://github.com/nyjin/herdr-peek && cd herdr-peek
herdr plugin link "$PWD"                    # 설치
herdr plugin uninstall nyjin.peek           # 제거
```

- **Rust가 없어도 됩니다.** herdr는 `bin/peek`을 실행하고, `bin/peek`은 플러그인 버전과 플랫폼에 맞는 릴리스 바이너리를 실행합니다. 처음 실행할 때 GitHub 릴리스 `v<버전>`에서 `peek-<os>-<arch>`를 `curl`로 내려받아(약 7 MB) `.sha256`으로 확인한 뒤, 플러그인 폴더의 `.release/<버전>/`에 둡니다. 플러그인을 업데이트하면 새 버전을 한 번 내려받고 옛 버전은 지웁니다.
- 릴리스의 Linux 바이너리는 릴리스보다 몇 분 늦게 올라갑니다. 그동안 새 버전을 Linux에서 실행하면 전에 받아 둔 바이너리를 실행하고, 그렇다고 한 줄로 알려 줍니다.
- **직접 빌드하려면:** 체크아웃에서 `cargo build --release`(Rust 툴체인 필요). 체크아웃의 빌드(`target/release/peek`)가 있으면 언제나 릴리스 바이너리보다 먼저 쓰입니다.

**플랫폼:** Apple silicon의 macOS, 그리고 glibc 2.35 이상인 x86_64·aarch64 Linux(Ubuntu 22.04, Debian 12 이상)이며 WSL2도 포함합니다. herdr 0.9.3 이상과 Kitty 그래픽을 지원하는 터미널(Ghostty, WezTerm, kitty)이 필요합니다. pane 안의 그림은 herdr의 표준 Kitty 그래픽으로 그리며, herdr 0.9.5는 이 기능이 기본으로 켜져 있습니다. 내려받기에는 `curl`이 필요합니다.

릴리스(`vX.Y.Z`, `main`에 머지할 때마다 만들어짐)에는 `peek-macos-aarch64`, `peek-linux-x86_64`, `peek-linux-aarch64`가 각자의 `.sha256`과 함께 붙습니다.

## Linux와 WSL에서

- **페이지는 Chrome이 그립니다.** peek은 `$PEEK_CHROME`을, 없으면 `PATH`에 있는 Chromium 계열 브라우저(Chrome, Chromium, Edge, Brave)를 씁니다. peek 전용 프로필로 headless로 띄우므로, 쓰던 브라우저의 프로필과 창은 건드리지 않습니다.
- **설치된 것이 없으면,** 처음 뜨는 뷰어가 Chrome for Testing에서 peek 전용 `chrome-headless-shell`(약 130 MB, 풀면 280 MB)을 `~/.cache/peek/chrome`에(`$XDG_CACHE_HOME`이 있으면 `$XDG_CACHE_HOME/peek/chrome`에) 내려받고, 진행 상황을 pane에 보여 줍니다. 백그라운드 확인으로 최신 상태를 유지합니다.
- **`peek chrome`**은 peek이 어떤 Chrome을 쓸지 알려 주고, 없으면 하나를 내려받습니다.
- **응답하지 않는 브라우저**는 7일 동안 건너뜁니다. `peek chrome`은 그 브라우저를 다시 시도하고, 응답하면 건너뛰기 기록을 지웁니다. `~/.cache/peek/chrome/skip.json`을 지우면 기록이 모두 사라집니다.
- **최소 설치 시스템:** Chrome에는 `libnss3` 같은 라이브러리가 필요합니다. peek이 빠진 라이브러리와 그것을 설치하는 `apt-get` 명령을 알려 줍니다.
- **한글을 비롯한 CJK 글자**에는 CJK 글꼴이 필요합니다: `fonts-noto-cjk`.
- **WSL:** WezTerm이나 Kitty 그래픽을 지원하는 다른 터미널을 쓰세요. Windows Terminal에서는 그림이 보이지 않습니다. 클립보드, 다크 모드 설정, 브라우저는 Windows의 것을 씁니다. peek은 `powershell.exe` 하나와 이야기하고, 주소는 `wslview`(없으면 `explorer.exe`)로 엽니다. WSL 뷰어의 첫 화면은 PowerShell이 뜨는 동안 잠시 기다립니다. 복사가 오래 기다리는 것은 Windows가 잠들었다 깬 직후, PowerShell이 다시 뜨는 동안뿐입니다.
- **X11과 Wayland의 클립보드:**
  - 뷰어에서 복사한 것은 뷰어가 실행되는 동안만 남습니다. 클립보드 관리자가 있으면 그것이 이어서 보관합니다.
  - Wayland에서는 data-control 프로토콜을 지원하는 컴포지터가 필요합니다. 없으면 peek은 XWayland를 씁니다.
- **Chrome의 프로필 폴더**(`peek-chrome-<pid>`)는 `$XDG_RUNTIME_DIR`에, 없으면 `/tmp`에 생깁니다. 뷰어가 뜰 때마다 끝난 뷰어의 폴더를 지우므로, 마지막 폴더는 다음 뷰어가 뜰 때까지 남습니다.

## SSH나 콘솔에서

herdr 서버가 SSH로 접속한 기계나 디스플레이가 없는 Linux 기계에서 돌면, 그 기계의 클립보드와 브라우저는 사용자의 것이 아닙니다.

- **선택해서 열기가 없습니다.** 그 액션을 실행하면 여기서는 쓸 수 없다고 알려 줍니다.
- **글자 복사**는 OSC 52로 사용자의 터미널에 보냅니다. 약 75 KB(base64로 100,000바이트)까지 되고, 그보다 크면 실패하고, 토스트가 `✕ Copy failed: too large for OSC 52`라고 알려 줍니다.
- **스크린샷**은 저장만 하고 복사하지 않습니다.
- **웹 주소**는 herdr 알림으로 보여 주니, 사용자의 기계에서 여세요.

어느 경우인지는 herdr 서버가 시작할 때의 환경에서 읽습니다. 데스크톱에서 시작한 서버에 나중에 SSH로 붙어도 로컬로 봅니다. `PEEK_ACCESS=local|wsl|ssh|console`로 바꿀 수 있습니다.

peek은 2026-11-17까지 [nyjin/herdr-skills](https://github.com/nyjin/herdr-skills)에 있었습니다(그곳의 버전은 0.6.0까지, 이 저장소의 릴리스는 0.1.0부터 다시 시작). 그곳에서 0.3.0까지는 이름이 glow-preview(`nyjin.glow-preview`)였습니다. 그것을 설치했다면 `herdr plugin uninstall nyjin.glow-preview`로 지운 뒤 peek을 설치하세요.

## 구성

- `src/`: 계층으로 나뉜 크레이트 하나입니다. 각 계층은 자기 계층과 그 아래 계층만 가져다 씁니다(`tests/layers.rs`가 검사). `base/`(데이터 타입, 순수 함수, 플랫폼 트레이트), `services/`(페이지, 테마, 페이지 스크립트, 경로 찾기, 선택해서 열기, 상태, herdr 호출), `core/`(뷰어의 상태와 규칙, 플랫폼 없이 테스트됨), 그리고 진입점인 `main.rs`(인자 처리만), `compose/`(OS와 접속 방식에 따라 어댑터를 고르는 유일한 곳), `cli/`, `driver/`(뷰어의 루프)가 있습니다. 어댑터가 플랫폼 트레이트를 구현합니다. `unix/`(터미널, 공유 메모리, 잠금, OSC 52), `portable/`(파일 감시, 브라우저로 열기, 메인 루프), `cdp/`(파이프로 연결한 headless Chrome), `linux/`(데스크톱 설정, X11·Wayland 클립보드), `wsl/`(PowerShell을 거친 Windows 클립보드, 설정, 브라우저)은 어디서나 빌드·테스트되고, `mac/`(WebKit 뷰, 메인 루프, 클립보드)은 macOS가 필요합니다.
- `bin/peek`: 체크아웃의 빌드를, 없으면 릴리스 바이너리를 실행합니다(위 설명).
- 릴리스: `.releaserc.json`, `.github/workflows/release.yml`, `scripts/set-version.sh`, `scripts/build-linux.sh`(`CLAUDE.md`의 "Releases").
- `scripts/test-linux.sh`: Linux 컨테이너에서 `cargo test`.
- `tests/`: `cargo test`. 저장소가 `*.ko.md`와 테스트 밖에서 영어인지도 검사합니다.
- `evals/`: 렌더링 실험과 측정 결과(`evals/results.md`). 스크린샷은 로컬에만 둡니다.
- 설계: `docs/superpowers/specs/2026-11-15-peek-webkit-viewer-design.md`, Linux·WSL·SSH는 `docs/superpowers/specs/2026-11-28-peek-linux-support-design.md`.
