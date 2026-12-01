# peek

[English](README.md) | **한국어**

[![Release](https://img.shields.io/github/v/release/nyjin/herdr-peek)](https://github.com/nyjin/herdr-peek/releases/latest)
[![CI](https://github.com/nyjin/herdr-peek/actions/workflows/release.yml/badge.svg)](https://github.com/nyjin/herdr-peek/actions/workflows/release.yml)
[![License](https://img.shields.io/github/license/nyjin/herdr-peek)](LICENSE)

herdr pane에 보이는 경로를 선택하면, peek이 그 파일을 옆 pane에 웹 페이지처럼 렌더링해 보여 줍니다. 표와 그림이
들어간 Markdown, 가리킨 줄로 이동한 소스 코드, 이미지와 HTML 페이지를 Kitty 그래픽으로 pane의 원래 해상도 그대로
그립니다.

에이전트가 출력한 경로를 그 자리에서 선택하면 대화 옆에서 바로 읽을 수 있고, 에이전트가 파일을 고치면 페이지도
따라 바뀝니다. macOS에 들어 있는 WebKit이 페이지를 그리므로(Linux에서는 headless Chrome) glow, bat, Python 같은
도구가 필요 없습니다.

![에이전트가 출력한 경로를 선택하면 옆 pane에 렌더링된 파일이 열립니다](assets/readme/select-to-open.gif)

peek은 파일을 고치지 않고, 페이지의 스크립트를 실행하지 않으며, 클립보드에서 읽은 내용을 저장하지 않습니다. 비밀번호
관리자가 비밀이라고 표시한 복사는 읽지 않고 건너뜁니다. macOS에서는 클립보드를 읽는 프로그램을 위한
[nspasteboard.org](https://nspasteboard.org/)의 약속을 따릅니다([peek이 클립보드를 다루는 방식](#peek이-클립보드를-다루는-방식)
참고).

## 기능

- **선택해서 열기.** 아무 pane에서나(Claude Code, 셸, 로그) 경로를 드래그하거나 더블클릭하면 됩니다. 따로 누를
  키는 없습니다.
- **화면의 경로 열기.** `prefix+f`를 누르면 포커스된 pane에 보이는 경로를 목록으로 보여 주고, 고른 것을 엽니다.
  클립보드가 아니라 pane을 읽습니다.
- **설정은 한곳에.** `peek: settings`에서 선택해서 열기를 끄고 켜고, 다이어그램 렌더러를 고릅니다.
- **링크 Ctrl+클릭.** 프로그램이 출력한 하이퍼링크는 peek에서, 웹 주소는 브라우저에서 열립니다.
- **렌더링된 페이지.** 표, 체크리스트, 각주, 그림이 들어간 Markdown, 강조 표시와 줄 번호가 붙은 소스
  코드, 이미지와 HTML 파일을 보여 줍니다.
- **그 줄로 이동.** `app/server.py:35`는 35번 줄에서 열리고 그 줄에 표시가 붙습니다.
- **파일을 따라감.** 파일이 저장되면 읽던 자리에서 페이지를 다시 그립니다.
- **찾기, 소스 보기, 확대.** `/`로 찾고(대소문자 구분, 단어 단위, 정규식 지원), `v`로 소스를 보고, 50~200 %
  사이에서 확대하고 축소합니다.
- **페이지 안의 링크.** 로컬 파일로 가는 링크는 같은 뷰어에서 열리고, `← Back`으로 돌아옵니다.
- **복사와 스크린샷.** 페이지의 글자를 선택하면 복사되고, `s`는 스크린샷을 저장하면서 복사합니다.
- **다이어그램과 수식.** 렌더러를 켜 두면 Mermaid, Graphviz, D2 블록과 수식을 페이지에 그립니다
  ([다이어그램과 수식](#다이어그램과-수식) 참고).
- **터미널의 색.** 페이지가 터미널의 배경색, 글자색, 링크 색을 따릅니다.
- **macOS, Linux, WSL2**(Windows Subsystem for Linux 2)에서 동작하고, SSH에서는 일부 기능만 지원합니다([지원
  환경](#지원-환경) 참고).

## 지원 환경

### 운영체제와 접속 방식

peek이 할 수 있는 일은 herdr 서버가 도는 컴퓨터와, 내가 그 컴퓨터 앞에 있는지에 따라 달라집니다.

| | macOS | Linux 데스크톱 | Windows의 WSL2 | SSH 접속, 또는 화면 없는 Linux |
|---|---|---|---|---|
| 컴퓨터 | Apple silicon | x86_64, aarch64. glibc 2.35 이상(Ubuntu 22.04, Debian 12 이후) | x86_64, aarch64 | 왼쪽 중 어느 것이든 |
| 페이지를 그리는 엔진 | 시스템의 WebKit | headless Chrome | headless Chrome | Mac은 WebKit, Linux는 headless Chrome |
| 선택해서 열기 | 됨 | 됨(X11. Wayland는 data-control이 있어야 하고, 없으면 컴포지터가 복사를 알려 줄 때만 XWayland) | 됨(Windows 클립보드) | 안 됨 |
| 화면의 경로 열기 | 됨 | 됨 | 됨 | 됨 |
| 글자 복사 | 됨 | 됨 | 됨, Windows 클립보드로 | 됨, OSC 52로 내 터미널에(약 75 KB까지) |
| 스크린샷 복사 | 됨 | 됨 | 됨, Windows 클립보드로 | 안 됨: 파일로만 저장 |
| 웹 주소를 여는 곳 | 기본 브라우저 | 기본 브라우저(`xdg-open`) | Windows 브라우저(`wslview`, 없으면 `explorer.exe`) | herdr 알림. 내 컴퓨터에서 열기 |
| 확인한 환경 | macOS 15, 매일 사용 | 컨테이너 안의 Debian 12(Xvfb 위 X11, headless sway 위 Wayland) | Windows의 Ubuntu 26.04, WezTerm nightly | macOS, Debian 12 |

어느 열에 해당하는지는 herdr 서버가 시작할 때의 환경으로 정합니다. 데스크톱에서 시작한 서버에 나중에 SSH로 붙어도
로컬로 봅니다. 이때 복사한 내용은 그 데스크톱의 클립보드로 갑니다. `PEEK_ACCESS=local|wsl|ssh|console`로 판단을
바꿀 수 있습니다.

### herdr와 터미널

peek은 herdr 터미널 클라이언트(`herdr` 0.9.3 이상)용 플러그인입니다. herdr 데스크톱 앱용 mod가 아닙니다.

그림은 herdr를 띄운 터미널을 거쳐 화면에 나옵니다. 그래서 그 터미널이 Kitty 그래픽을 지원하고, herdr의 표준 Kitty
그래픽이 켜져 있어야 합니다(herdr 0.9.5부터 기본으로 켜짐).

| 터미널 | peek 페이지 표시 |
|---|---|
| Ghostty | 됨, 매일 사용 |
| WezTerm | 됨. nightly 빌드와 `enable_kitty_graphics = true`가 필요([한계](#한계) 참고) |
| kitty | 될 것으로 예상(Kitty 그래픽 지원). 아직 확인 전 |
| Windows Terminal, Terminal.app | 안 됨: Kitty 그래픽이 없음 |

## 설치, 업데이트, 제거

```sh
herdr plugin install nyjin/herdr-peek
```

- **Rust가 없어도 됩니다.** 첫 실행에서 플러그인 버전의 GitHub 릴리스에 있는 내 플랫폼용 바이너리(약 7 MB)를
  `curl`로 내려받고 `.sha256`으로 확인합니다.
- **첫 실행.** 설치한 뒤 처음 pane을 옮기면 peek이 [`peek: settings`](#설정)를 한 번 엽니다. 이 화면이 선택해서
  열기가 무엇을 읽는지 알려 주고, peek은 [화면의 경로 열기](#화면의-경로-열기)용 `prefix+f`를 추가합니다. 선택해서
  열기는 그때 시작하고, 그 전에는 아무것도 읽지 않습니다.
- **다시 시작하지 않아도 됩니다.** 설치할 때도 업데이트할 때도, 다음에 pane을 옮기면 새 버전이 이어받습니다.
  0.8.2 이하에서 돌던 선택해서 열기 프로세스는 herdr를 다시 시작할 때까지 그대로 돕니다.
- **모든 herdr 세션**에서 쓸 수 있습니다. herdr는 플러그인을 사용자 단위로 등록합니다.
- **업데이트**는 `herdr plugin update nyjin.peek`입니다.
- **제거**는 `herdr plugin uninstall nyjin.peek`입니다. peek이 다른 곳에 남기는 것은
  [peek이 쓰는 파일](#peek이-쓰는-파일)에 있습니다.

## 빠른 시작

1. 설치한 뒤 다른 pane으로 한 번 옮깁니다. `peek: settings`가 열리면 읽어 보고 `q`로 닫습니다.
2. 화면에 경로를 띄웁니다. 에이전트에게 문서를 쓰게 하거나, 셸 pane에서 `ls docs/*.md`를 실행합니다.
3. 경로를 드래그하거나 더블클릭합니다. peek이 포커스를 가져가지 않고 오른쪽 pane에 파일을 엽니다. `prefix+f`를
   눌러 목록에서 골라도 됩니다.
4. 휠이나 `j`, `k`로 스크롤하고, `/`로 찾고, `v`로 소스를 봅니다.
5. `q`로 뷰어를 닫습니다.

## 파일 열기

### 경로 선택하기

지금 탭의 아무 pane에서나 경로를 드래그하거나 더블클릭합니다. 선택한 pane 옆에 열립니다.

- 선택한 글자에 `/`, 파일 확장자, `:줄번호` 가운데 하나가 있어야 합니다. 그래서 그냥 단어(`peek`, `LICENSE`)를 선택하면 아무것도
  열지 않습니다.
- 줄인 경로(`docs/a.md`, `…/deep/a.md`, `a.md`)는 pane의 작업 폴더, git 체크아웃, Claude 세션의 scratchpad와
  대화 기록에서 찾습니다. 하나면 바로 열고, 여럿이면 번호 목록을 보여 주고, 없으면 herdr 알림을 띄웁니다.
- 경로 바로 뒤에 붙은 조사는 무시합니다. `kitty.rs:58에`를 선택해도 58번 줄이 열립니다. 한글 폴더와 파일 이름은
  선택한 그대로 엽니다.
- [`peek: settings`](#설정)나 herdr 액션 `peek: select to open on/off`로 끄고 켭니다. 꺼져 있는 동안 peek은
  클립보드를 전혀 보지 않습니다.

### 왜 클립보드로 동작하나

herdr는 일반 텍스트로 출력된 경로를 클릭할 수 있게 해 주지 않고, 글자를 선택해도 플러그인에 알려 주지 않습니다.
선택 이벤트도, herdr 자신이 복사했다는 이벤트도 없습니다. 대신 마우스로 선택한 글자를 모두 시스템 클립보드에
복사합니다(`copy_on_select`, 기본으로 켜져 있음). peek은 클립보드를 지켜보다가 이 복사를 신호로 씁니다. 복사된
글자가 지금 탭의 pane 화면에 있고 파일을 가리키면, 그 pane 옆에 엽니다.

그래서 에이전트가 출력하는 내용은 그대로이고, herdr와 셸 사이에 끼어드는 것도 없으며, 선택만 하면 됩니다. 대신
클립보드는 누가 복사했는지 알려 주지 않으므로, peek은 herdr의 복사만이 아니라 모든 복사를 보게 됩니다. 이것을
어떻게 다루는지는 다음 절에 있습니다. herdr가 자신의 복사를 플러그인에 알려 주게 되면, peek은 그것을 쓰고
클립보드는 더 지켜보지 않을 것입니다.

그 밖에도 다음과 같은 점이 따릅니다.

- 복사하려고 경로를 선택해도 열립니다(포커스는 가져가지 않습니다). 방해가 되면 선택해서 열기를 끄세요.
- 같은 글자를 연달아 두 번 선택하면 한 번만 열립니다. herdr는 클립보드에 이미 있는 글자를 다시 복사하지 않습니다.
- 프로그램이 두 줄로 나눠 출력한 경로는 한 줄에 있는 부분(파일 이름 등)을 선택해야 열립니다.
- `copy_on_select`가 켜져 있어야 합니다. SSH로 붙은 herdr 클라이언트는 자기 컴퓨터의 클립보드에 복사하므로 peek이
  볼 수 없습니다.

### peek이 클립보드를 다루는 방식

peek은 클립보드에서 읽은 내용을 저장하지 않고, 프로그램이 비밀이라고 표시한 복사는 읽지 않고 건너뛰며, 선택해서
열기가 꺼져 있으면 클립보드를 전혀 보지 않습니다.

**복사 하나를 처리하는 순서.** herdr 서버마다 하나씩 도는 감시 프로그램이 다음 단계를 차례로 밟고, 어느
단계에서든 멈추면 거기서 끝냅니다.

1. **볼 수 있는가.** 선택해서 열기가 꺼져 있거나, 설치한 뒤 [`peek: settings`](#설정)가 아직 한 번도 보이지
   않았으면 여기서 멈추고 클립보드에 아무것도 묻지 않습니다. 다시 켜도 그사이에 복사한 것은 열지 않습니다.
2. **무언가 바뀌었는가.** 150 ms마다 클립보드의 변경 번호를 봅니다. macOS는 pasteboard의 change count, WSL은
   Windows 클립보드의 sequence number입니다. Linux에서는 X11(XFixes)이나 Wayland(data-control)가 새 복사를 알려
   줍니다. 어느 것도 복사된 내용은 읽지 않습니다.
3. **표시가 없는가.** 복사의 형식 이름만 읽고, 내용은 읽지 않습니다. 아래 표의 표시가 붙은 복사는 건너뛰고,
   글자를 끝내 읽지 않습니다.
4. **peek 자신의 복사가 아닌가.** peek 뷰어에서 복사한 것은 건너뜁니다.
5. **글자를 읽고,** 변경 번호와 형식 이름을 다시 봅니다. 읽는 사이에 다른 복사가 들어왔거나 표시가 생겼으면 읽은
   글자를 쓰지 않고 버립니다.
6. **메모리에서 맞춰 봅니다.** 글자를 지금 탭의 pane 화면들과 비교해, 그중 한 화면에 보이는 경로일 때만 파일을
   엽니다. 그 뒤 글자는 버립니다. 디스크에는 아무것도 쓰지 않고, `~/.local/state/peek/watch.log`에는 연 파일과
   오류만 남습니다.

**보호된 복사.** 비밀을 복사하는 프로그램은 클립보드를 지켜보는 프로그램이 건드리지 않도록 복사에 표시를 붙일 수
있습니다. macOS의 표시는 [nspasteboard.org](https://nspasteboard.org/)의 약속을 따르고, Maccy나 Alfred 같은
클립보드 기록 앱도 이를 지킵니다. Windows와 Linux에는 각자의 표시가 있습니다. peek은 3단계에서, 무엇이든 읽기
전에 형식 이름으로 이 표시를 확인합니다.

| 시스템 | 표시 | 뜻 | peek의 처리 |
|---|---|---|---|
| macOS | `org.nspasteboard.ConcealedType` | 비밀번호 같은 기밀 데이터 | 읽지 않고 건너뜀 |
| macOS | `org.nspasteboard.TransientType` | 잠깐만 머무는 복사(클립보드를 거쳐 붙여 넣고 원래대로 돌려놓는 프로그램 등) | 읽지 않고 건너뜀 |
| macOS | `org.nspasteboard.AutoGeneratedType` | 사용자가 아니라 프로그램이 스스로 넣은 복사 | 읽지 않고 건너뜀 |
| macOS | `com.agilebits.onepassword`, `com.typeit4me.clipping`, `de.petermaurer.TransientPasteboardType`, `Pasteboard generator type`, `net.antelle.keeweb` | 같은 뜻의 예전 앱 고유 표시. Maccy도 건너뜀 | 읽지 않고 건너뜀 |
| macOS | `com.apple.is-remote-clipboard` | 내 다른 기기에서 온 복사(유니버설 클립보드) | 읽지 않고 건너뜀. herdr의 선택일 수 없음 |
| Windows(WSL) | `ExcludeClipboardContentFromMonitorProcessing` | 클립보드 감시 프로그램은 처리하지 말라는 Windows의 형식 | 읽지 않고 건너뜀 |
| Linux | `x-kde-passwordManagerHint` | 비밀번호 관리자를 위한 KDE의 약속. KeePassXC가 붙임 | 읽지 않고 건너뜀. 값도 읽지 않음 |

이 방법은 복사하는 프로그램이 표시를 붙일 때만 통합니다. 비밀번호 관리자는 붙입니다. 표시가 없는 복사는 어느
프로그램의 것이든 5단계에서 읽고 6단계에서 메모리에서만 비교하며, pane 화면에 보이는 경로가 아니면 아무것도 열지
않고 버립니다.

### 화면의 경로 열기

`prefix+f`를 누르거나 herdr 액션 `peek: open a path on screen`을 실행합니다. peek이 포커스된 pane을 읽어, 그 화면에서
파일을 가리키는 경로를 선택할 때와 같은 규칙으로 찾아 목록으로 보여 줍니다. 가장 최근에 출력된 것부터 20개까지입니다.

- 경로가 하나면 바로 pane 옆에 엽니다. 여럿이면 번호 목록을 보여 주고, 숫자나 Enter로 열고 `q`로 닫습니다. 하나도
  없으면 herdr 알림을 띄웁니다.
- 클립보드가 아니라 pane을 읽으므로 SSH나 콘솔에서도 됩니다.
- peek은 설치한 뒤 처음 실행될 때 herdr의 `config.toml`에 `prefix+f`를 한 번 추가합니다. 그 키를 이미 내 설정이나
  herdr 기본값에서 쓰고 있으면 아무것도 추가하지 않습니다.

<details>
<summary>peek이 추가하는 항목과 키를 바꾸는 법</summary>

peek은 herdr의 `config.toml`(`$HERDR_CONFIG_PATH`, 없으면 `$XDG_CONFIG_HOME/herdr/config.toml`, 그것도 없으면
`~/.config/herdr/config.toml`) 끝에 다음을 붙이고 herdr가 설정을 다시 읽게 합니다. 파일의 나머지는 그대로 둡니다.

```toml
# added by peek
[[keys.command]]
key = "prefix+f"
type = "plugin_action"
command = "nyjin.peek.open-path"
description = "peek: open a path on screen"
```

- 키를 바꾸려면 이 항목을 고치고, 없애려면 지우면 됩니다. peek은 다시 추가하지 않습니다.
- `prefix+f`를 이미 쓰고 있었거나 이 액션에 이미 키가 있었다면, [`peek: settings`](#설정)에 그 키나 "no key"가
  보입니다. 같은 방법으로 원하는 키에 묶으면 됩니다.
- `herdr --remote`로 붙은 클라이언트는 자기 컴퓨터의 키 설정을 쓰므로, 그 컴퓨터의 `config.toml`에도 같은 항목을
  넣어야 합니다.

</details>

### 링크 Ctrl+클릭

![파일:줄 하이퍼링크를 Ctrl+클릭하면 그 줄에서 소스가 열립니다](assets/readme/ctrl-click.gif)

herdr는 **Control**을 누른 채 클릭할 때만(macOS에서도), 그리고 다음 두 종류의 글자에서만 클릭을 플러그인에 넘깁니다.

- 프로그램이 출력한 하이퍼링크(OSC 8, 터미널 하이퍼링크). 대상이 무엇이든(`file:///Users/me/a.md`, `docs/a.md`, `src/app.rs:42`)
  peek에서 열립니다.
- 일반 텍스트로 출력된 웹 주소(`http://`, `https://`). 브라우저에서 열립니다.

일반 텍스트로 출력된 경로는 클릭할 수 없으니 선택하세요.

### 보여 주는 방식

| 여는 것 | 보여 주는 모습 |
|---|---|
| `.md`, `.markdown` 파일 | 렌더링된 Markdown(표, 체크리스트, 각주, 그림). `v`로 소스 보기 |
| 소스 파일(`.py` `.ts` `.rs` `.java` `.kt` `.go` …). 끝에 `:줄번호`가 있으면 그 줄에 표시 | 강조 표시와 줄 번호가 붙은 소스 |
| 이미지(`.png` `.jpg` `.gif` `.webp` `.svg`)나 `.html` 파일 | 이미지, 또는 자체 스타일이 적용된 페이지 |
| 다이어그램 파일(`.mmd` `.dot` `.d2`) | 렌더러를 켰으면 그림. `v`로 텍스트 보기 |

- 선택하거나 클릭한 pane마다 뷰어가 하나씩 붙습니다.
- 페이지 스크립트는 실행하지 않습니다. Markdown 안의 HTML은 보이기만 하고 동작하지 않으며, HTML 파일은 스타일시트를
  유지하되 스크립트는 꺼 둡니다. 원격 이미지는 불러옵니다. 다이어그램과 수식은 렌더러를 켜면 그림으로
  보입니다([다이어그램과 수식](#다이어그램과-수식) 참고).

## 설정

![peek: settings 화면: 화면의 경로 열기 키, 선택해서 열기, 다이어그램 렌더러](assets/readme/settings.png)

herdr 액션 `peek: settings`를 실행합니다. Space로 커서가 있는 줄을 고르고, Enter로 바꾼 것을 모두 적용하고, `q`로
닫습니다.

- **Open a path on screen**: herdr 설정에서 이 기능에 묶인 키를 보여 줍니다([화면의 경로 열기](#화면의-경로-열기)
  참고).
- **Select to open**: 선택해서 열기를 켜고 끕니다. SSH나 콘솔에서는 쓸 수 없다고 나옵니다.
- **Diagrams**: 렌더러 목록입니다([다이어그램과 수식](#다이어그램과-수식) 참고).

peek은 설치한 뒤 처음 pane을 옮길 때, 선택해서 열기가 무엇이든 읽기 전에 이 화면을 한 번 저절로 엽니다. 처음
0.5초 동안은 키를 받지 않으므로, 치고 있던 글자가 설정을 바꾸지 않습니다. 직접 열었든 저절로 열렸든 이 화면을
한 번 보면 아래의 다이어그램 안내도 본 것으로 칩니다.

## 뷰어에서 읽기

### 파일을 따라갑니다

![에이전트가 파일을 저장하자 새 절이 페이지에 나타납니다](assets/readme/follows-saves.gif)

에이전트가 저장하든 직접 저장하든 같습니다. 위 GIF에서는 에이전트가 문서 끝에 절을 덧붙이자, 끝을 보던 화면에 그 절이 바로 나타납니다.

### 찾기와 소스 보기

![단어를 찾아 결과를 차례로 넘긴 뒤 소스 보기로 바꿉니다](assets/readme/find-and-source.gif)

`/`를 누르면 찾기 줄이 열립니다. 글자를 입력하고, `Enter`나 `↓`로 다음 결과, `Shift-Enter`나 `↑`로 이전 결과로
가고, `Esc`로 닫습니다. `Alt-c`는 대소문자 구분, `Alt-w`는 단어 단위, `Alt-r`는 정규식입니다. `v`는 렌더링된 페이지와
소스를 오갑니다.

### 페이지 안의 링크

![링크를 따라 다른 문서로 갔다가 돌아옵니다](assets/readme/links-and-back.gif)

링크에 마우스를 올리면 맨 아래 줄에 어디로 가는지 보입니다. 로컬 파일은 같은 뷰어에서, 웹 주소는 브라우저에서
열리고, `#앵커`는 그 위치로 스크롤합니다. `← Back`(또는 `h`)으로 돌아옵니다.

### 복사와 스크린샷

![첫 문단을 드래그하자 복사 토스트가, s를 누르자 스크린샷 토스트가 뜨는 장면](assets/readme/copy-and-screenshot.gif)

페이지를 드래그하거나 단어를 더블클릭하고 버튼을 놓으면, 페이지에 보이는 그대로 복사됩니다(소스 보기에서는 줄 번호
없이 파일의 줄 그대로). `s`는 pane의 스크린샷을 저장하고 그림으로 복사합니다. 선택은 `Esc`를 누르거나, 클릭하거나,
다른 페이지로 갈 때까지 남아 있습니다.

### 위쪽 바와 키

![위쪽 바에 마우스를 올리면 항목 이름이 보이고, More에 확대와 스크린샷이 있습니다](assets/readme/top-bar.gif)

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

모든 명령은 herdr 액션으로도 있습니다(`peek: reload`, `peek: zoom in` …).

<details>
<summary>명령을 키에 묶는 법과 그 밖의 peek 액션</summary>

herdr의 `config.toml`에 항목을 넣습니다. herdr는 플러그인 액션을 플러그인 id, 점, 액션 id로 부릅니다.

```toml
[[keys.command]]
key = "prefix+v"
type = "plugin_action"
command = "nyjin.peek.toggle-view"
```

이 밖의 peek 액션: `peek: open a path on screen`, `peek: settings`, `peek: select to open on/off`,
`peek: diagrams`, `peek: open the clicked path or link`.

</details>

## 다이어그램과 수식

다이어그램 형식마다 렌더러가 따로 있고, peek은 렌더러를 켤 때만 내려받습니다. 렌더러는
[`peek: settings`](#설정)의 Diagrams에 있고, 액션 `peek: diagrams`는 이 화면을 그 자리에서 엽니다. 켜지 않은 형식이
있는 페이지를 처음 보여 줄 때는 설정 화면을 아직 본 적이 없다면 페이지가 화면에 나온 직후 peek이 이 화면을 한 번
열어 주고, 그 뒤로는 다시 열지 않습니다.

| 형식 | 쓰는 법 | 내려받는 크기 |
|---|---|---|
| Mermaid | `mermaid` 코드 블록 | 5.5 MB |
| Graphviz | `dot` 또는 `graphviz` 코드 블록 | 1.3 MB |
| D2 | `d2` 코드 블록 | 4.9 MB |
| 수식 | `$…$`, `$$…$$` 또는 `math` 코드 블록 | 0.5 MB |

Space로 형식을 고르고 Enter를 누르면 렌더러를 내려받습니다. 선택을 풀고 Enter를 누르면 지웁니다. 열려 있는
뷰어는 키를 누르지 않아도 그림을 바로 보여 줍니다.

- 켜지 않은 형식은 코드로 보이고, 그 형식의 첫 블록 위에 켜는 방법을 한 줄로 알려 줍니다.
- 오류가 있는 블록은 코드와 렌더러의 오류 메시지를 보여 주고, 페이지의 나머지는 그대로 그립니다.
- 다이어그램 파일(`.mmd`, `.dot`, `.d2`)은 그림으로 열리고, `toggle rendered/source`로 텍스트를 봅니다.

<details>
<summary>렌더러를 어디서 받고 어떻게 돌리나</summary>

- 그린 다이어그램은 캐시에 남기 때문에, 다시 연 페이지는 렌더러를 돌리지 않고 바로 보여 줍니다. 수식은 몇
  밀리초면 그려지므로 매번 새로 그립니다.
- 렌더러는 선택한 뒤에만 jsDelivr에서 내려받고, 파일마다 peek에 고정된 sha256과 맞는지 확인합니다. peek
  업데이트로 새 버전이 고정되면 다음 뷰어가 백그라운드에서 내려받습니다.
- Graphviz나 D2 블록이 있는 페이지는 렌더러가 돌 수 있도록 WebAssembly(`'wasm-unsafe-eval'`)를 허용합니다.
  페이지 스크립트는 그대로 꺼져 있고, 렌더러는 찾기나 선택처럼 peek 자신의 스크립트로 돕니다.

</details>

## 색과 글꼴

페이지는 터미널의 색을 따릅니다. 배경, 글자, 링크, 찾기 표시가 터미널의 색을 쓰고, 소스 강조 표시는 터미널의 16색을 씁니다.
Ghostty에서는 코드에 Ghostty의 `font-family`를 씁니다. 터미널 테마나 시스템의 밝기 설정을 바꿨다면 `r`을 누르세요.

## Linux와 WSL

Linux와 WSL에서는 headless Chrome이 페이지를 그립니다. 설치된 것을 쓰고, 없으면 peek이 내려받습니다.

<details>
<summary>Chrome, 라이브러리, WSL, X11과 Wayland</summary>

- **Chrome이 페이지를 그립니다.** `$PEEK_CHROME`을 먼저 쓰고, 없으면 `PATH`에 있는 Chromium 계열 브라우저(Chrome,
  Chromium, Edge, Brave)를 peek 전용 프로필로 headless로 띄웁니다. 쓰던 브라우저의 프로필과 창은 건드리지 않습니다.
- **브라우저가 없으면** 첫 뷰어가 Chrome for Testing에서 `chrome-headless-shell`(약 130 MB, 풀면 280 MB)을
  `~/.cache/peek/chrome`에 내려받습니다. pane에 진행 막대가 보이고, 이후로는 최신 버전을 유지합니다. `peek chrome`은
  peek이 쓸 Chrome을 알려 주고, 없으면 내려받습니다.
- **최소 설치 시스템:** Chrome에 `libnss3` 같은 라이브러리가 없으면, peek이 빠진 것과 설치할 `apt-get` 명령을
  알려 줍니다. 한글, 중국어, 일본어를 보려면 CJK(한중일) 글꼴 `fonts-noto-cjk`가 필요합니다.
- **WSL:** Kitty 그래픽을 지원하는 터미널을 쓰세요([herdr와 터미널](#herdr와-터미널) 참고). 클립보드와 브라우저는 Windows의 것을 씁니다. Windows의 다크 모드는 터미널이 배경색을 알려 주지 않을 때만
  따릅니다.
- **X11과 Wayland:** 뷰어에서 복사한 내용은 클립보드 관리자가 붙잡지 않는 한 뷰어가 떠 있는 동안만 남습니다.
  선택해서 열기는 Wayland의 data-control 프로토콜로 복사를 알아채고, 컴포지터에 그것이 없으면 X11(XWayland
  포함)로 알아챕니다. [한계](#한계)를 참고하세요.

</details>

## 한계

- **폴더**는 아직 열지 않습니다.
- **다이어그램과 수식:**
  - Mermaid, Graphviz, D2와 수식을 그립니다. PlantUML, Vega-Lite 같은 그 밖의 형식은 코드로 보입니다.
  - Mermaid 아키텍처 다이어그램은 Mermaid에 들어 있는 아이콘만 그립니다. `logos:aws-s3` 같은 아이콘 팩은
    네트워크에서 불러와야 하는데, peek의 페이지는 네트워크에서 아무것도 불러오지 않습니다.
  - 한 페이지의 다이어그램은 5초 안에 그려야 합니다. 그때까지 다 그리지 못한 블록은 코드와
    "renderer timed out"을 보여 줍니다.
  - 수식을 켜 두면 `**$HOME** and **$PATH**` 같은 줄에서 두 달러 기호 사이를 수식으로 읽어 굵은 글씨가
    풀립니다.
- **선택해서 열기:**
  - [왜 클립보드로 동작하나](#왜-클립보드로-동작하나)에 적은 한계가 있습니다.
  - data-control이 없는 Wayland 데스크톱에서는 컴포지터가 XWayland에 복사를 알려 줄 때만 됩니다. peek은 이것을
    찾으려고 클립보드를 150 ms마다 읽지 않습니다. 일부러 그렇게 했습니다.
  - Linux에서 클립보드 관리자가 비밀번호 관리자의 복사를 표시 없이 넘겨받으면, 그 글자는 표시 없는 채로 peek에
    전해집니다.
- **스크린샷**은 `/tmp` 아래에 저장되고 `/tmp`는 재시작할 때 비워질 수 있으니, 남길 것은 복사해 두세요.
- **WezTerm**은 nightly 빌드(20261129에서 확인)에서 `~/.wezterm.lua`에 `enable_kitty_graphics = true`를 넣어야
  페이지가 보입니다. 이 설정은 기본으로 꺼져 있습니다. 정식판 20240203에서는 빈 pane만 보입니다.

## 문제 해결

먼저 로그를 보세요. 뷰어는 `/tmp/peek-<uid>/<project>/<session>/`의 `viewer.log`, 선택해서 열기는
`~/.local/state/peek/watch.log`입니다.

<details>
<summary><b>경로를 선택해도 아무것도 열리지 않습니다</b></summary>

- 경로가 지금 탭의 pane 화면에 있고, `/`, 확장자, `:줄번호` 가운데 하나를 포함해야 합니다.
- herdr 설정에서 `copy_on_select`가 켜져 있고, 선택해서 열기도 켜져 있어야 합니다(액션
  `peek: select to open on/off`가 상태를 알려 줍니다).
- 설치한 뒤에는 `peek: settings`가 한 번 보이기 전까지 선택해서 열기가 기다립니다. 이 화면은 처음 pane을 옮길 때
  열립니다. 비밀번호 관리자가 표시한 복사는 일부러 건너뜁니다.
- `watch.log`로 감시 프로그램이 도는지와 무엇을 열었는지 알 수 있습니다. SSH에서는 선택해서 열기를 쓸 수 없습니다.
</details>

<details>
<summary><b><code>prefix+f</code>를 눌러도 아무 일도 없습니다</b></summary>

`peek: settings`가 herdr 설정에서 화면의 경로 열기에 묶인 키를 보여 줍니다. peek이 추가하기 전에 이미 `prefix+f`를
쓰고 있었다면 "no key"가 보입니다. `[[keys.command]]` 항목으로 키를 묶으세요([화면의 경로 열기](#화면의-경로-열기)
참고). 키 없이도 액션 `peek: open a path on screen`으로 쓸 수 있습니다.
</details>

<details>
<summary><b>뷰어는 열리는데 그림이 안 보입니다</b></summary>

쓰는 터미널이 [herdr와 터미널](#herdr와-터미널)의 표에서 "됨"인지 확인하세요.
</details>

<details>
<summary><b>Linux에서 Chrome을 시작하지 못했다고 나옵니다</b></summary>

`peek chrome`을 실행하세요. peek이 시도하는 브라우저와 빠진 라이브러리, 그것을 설치할 `apt-get` 명령을 알려 주고,
브라우저가 없으면 내려받습니다. 답하지 않은 브라우저는 7일 동안 건너뛰며, `peek chrome`으로 다시 시도합니다.
</details>

<details>
<summary><b>WSL에서 웹 주소가 열리지 않습니다</b></summary>

peek은 웹 주소를 `wslview`로, 없으면 `explorer.exe`로 엽니다. 그래서 WSL의 Windows 연동이 동작해야 합니다. WSL
셸에서 `explorer.exe .`를 실행해 Windows 폴더 창이 열리면 됩니다.
</details>

## peek이 쓰는 파일

peek은 페이지와 스크린샷을 `/tmp` 아래에, 상태를 `~/.local/state/peek`에, 내려받은 것을 `~/.cache/peek`에 두고,
herdr의 `config.toml`에 항목 하나를 추가합니다.

<details>
<summary>파일과 폴더 전체</summary>

```text
/tmp/peek-<uid>/<project>/<session>/      본인만 접근(0700). <session>은 pane의 Claude 세션, 없으면 pane-<id>
  screenshots/<time>-<document>.png       스크린샷
  browser/, pages/                        브라우저에 넘긴 페이지와 뷰어가 불러온 페이지
  viewer.log                              마지막 뷰어 실행의 시간 기록과 오류
~/.local/state/peek/                      뷰어마다 보여 주는 파일, 확대 비율, 선택해서 열기 설정, watch.log,
                                          diagrams.json(다이어그램 목록을 한 번 열었는지), notice.json(peek:
                                          settings를 보여 줬는지), keys.json(herdr 설정마다 키를 추가했는지),
                                          pick.json(화면에서 찾은 경로 목록을 팝업에 넘기는 임시 파일, 읽으면
                                          지움)
~/.config/herdr/config.toml               prefix+f용 [[keys.command]] 항목 하나, 한 번만 추가
~/.cache/peek/chrome/                     Linux: peek 전용 chrome-headless-shell
~/.cache/peek/renderers/                  선택한 다이어그램 렌더러, 그리고 그린 그림의 캐시 svg/(최대 64 MB)
<플러그인 폴더>/.release/<버전>/peek        내려받은 바이너리
```

</details>

## 로드맵

- **peek 안에서 웹 페이지 보기.** 지금은 웹 주소를 브라우저에서 엽니다. 로컬 파일처럼 뷰어 안에서 보여 주는 방식을
  검토하고 있습니다.

## 기여

[CONTRIBUTING.md](CONTRIBUTING.md)를 보세요.

## 라이선스

[Apache License 2.0](LICENSE)
