# QuicMic

**별도의 앱 설치 없이 웹 브라우저만으로 스마트폰이나 태블릿을 PC용 저지연 무선 마이크로 사용하는 프로그램입니다.**

> 이 저장소는 [`Fix3dll/QuicMic`](https://github.com/Fix3dll/QuicMic)에서 한국어 지원 추가와 일부 사용성 개선만을 위해 포크한 프로젝트입니다.

<p align="center">
  <a href="LICENSE.md"><img alt="License: GPL-3.0" src="https://img.shields.io/badge/license-GPL--3.0-blue"></a>
  <a href="https://github.com/bIbE-code/QuicMic/releases"><img alt="Platforms: Windows, macOS" src="https://img.shields.io/badge/platforms-Windows%20%7C%20macOS-lightgrey"></a>
  <a href="https://www.rust-lang.org"><img alt="Built with Rust" src="https://img.shields.io/badge/built%20with-Rust-orange"></a>
</p>

QuicMic는 PC에서 서버를 실행하고, 마이크가 있는 기기의 브라우저로 접속해 오디오 신호를 실시간으로 전달합니다. 클라이언트는 마이크 원본 오디오를 PCM으로 인코딩하여 **WebTransport (QUIC/UDP)** — 미지원 시 **WebSocket (TCP)** 자동 폴백 — 으로 PC에 전송하며, PC의 가상 오디오 장치(VB-CABLE, BlackHole 등)로 출력해 Discord, OBS, Zoom, 게임 등 다른 프로그램에서 스마트폰을 마이크로 사용할 수 있습니다.

![QuicMic terminal UI](assets/tui.png)

## 변경점

- **Linux 지원 제거** - Linux 환경에서는 개선할 큰 불편을 찾지 못했습니다. Fix3dll/QuicMic를 사용하면 좋겠습니다.
- **UI 추가** - 계속 실행될 필요가 있는 터미널 없이도 실행 가능한 UI를 추가했습니다. UI 창을 유지하지 않고도 서비스가 유지됩니다
- **설정 저장 추가** - 마이크 설정 등이 저장됩니다
- **한국어 지원** - 한국어를 지원합니다
- 이외 자잘한 변경점

---

## ✨ 주요 기능

- **저지연** — LAN 환경의 비신뢰성 QUIC datagram 전송, lock-free SPSC ring buffer, 실시간 Catmull-Rom cubic resampling으로 지연 시간을 최소화합니다.
- **클라이언트 무설치** — 웹 페이지 형태로 동작하므로 iOS Safari, Android Chrome, 데스크톱 브라우저에서 바로 사용할 수 있습니다.
- **데스크톱 앱 및 시스템 트레이** — 단일 프로세스 데스크톱 UI를 제공합니다.
- **보안 연결** — 무작위 6자리 PIN과 IP별 무차별 대입 잠금(5회 실패 시 30초 차단), constant-time 비교, same-origin 검증을 적용합니다.
- **QR 코드 연결** — 데스크톱 UI 또는 터미널에 표시되는 QR 코드를 스캔하면 PIN이 자동으로 채워진 연결 페이지가 열립니다.
- **실시간 오디오 조절** — Noise Gate, Gain, Latency Recovery 슬라이더를 스마트폰에서 실시간으로 조절할 수 있습니다.
- **Eco Mode** — 스트리밍을 유지한 채 검은 화면 오버레이와 Wake Lock을 활성화합니다.
- **안정적인 연결 및 복구** — 일시적인 네트워크 끊김 시 자동 재연결, F5 새로고침 시 즉시 세션 인계, 오디오 출력 장치 분리 시 자동 복구, 서버 종료의 결정론적 감지를 지원합니다.
- **설정 영구 저장 및 단일 바이너리** — 데스크톱과 CLI 모두 YAML 설정 파일을 공유하며, 웹 에셋이 바이너리에 내장되어 별도 런타임 의존성 없이 실행할 수 있습니다.

---

## 🖼️ 스크린샷

![QuicMic web UI](assets/web-ui.png)

---

## 📦 요구 사항

- PC에 설치된 **가상 오디오 출력 장치**([설정 방법](#-가상-오디오-장치-설정) 참고). QuicMic가 수신한 오디오를 해당 장치로 출력하면, 다른 앱에서 그 장치를 마이크 입력으로 선택합니다.
- PC와 **동일한 LAN 네트워크**에 연결된 모바일/태블릿/PC 기기.
- **호환 브라우저**([지원 브라우저](#-지원-브라우저) 참고).

---

## 🎚️ 가상 오디오 장치 설정

QuicMic는 오디오를 가상 오디오 장치로 출력합니다. 사용 중인 OS에 맞는 가상 오디오 인터페이스를 설치하세요. 기본값으로 동작하지 않을 경우 설정(또는 `--device`)에서 장치 이름을 지정할 수 있습니다.

<details>
<summary><b>Windows</b> — VB-CABLE</summary>

1. [VB-CABLE](https://vb-audio.com/Cable/)을 설치합니다. QuicMic의 Windows 기본 출력 대상은 `CABLE Input`입니다.
2. 마이크를 사용할 프로그램(Discord, OBS 등)의 입력 장치에서 **`CABLE Output`** 을 선택하세요.

</details>

<details>
<summary><b>macOS</b> — BlackHole</summary>

1. [BlackHole](https://existential.audio/blackhole/)을 설치합니다(예: `brew install blackhole-2ch`). QuicMic의 macOS 기본 출력 대상은 `BlackHole`입니다.
2. 마이크를 사용할 프로그램의 입력 장치에서 **`BlackHole 2ch`** 를 선택하세요.

</details>

---

## ⬇️ 설치 방법

### 릴리스 바이너리 다운로드

[**Releases**](https://github.com/bIbE-code/QuicMic/releases) 페이지에서 OS에 맞는 빌드(Windows / macOS, `x86_64` / `arm64`)를 다운로드하고 압축을 푼 뒤 실행하세요.

> **서명되지 않은 바이너리 안내:** 배포 빌드는 코드 서명이 되어 있지 않아 최초 실행 시 OS 경고가 표시될 수 있습니다.
> - **Windows (SmartScreen):** **추가 정보 → 실행**을 클릭하세요.
> - **macOS (Gatekeeper):** 바이너리를 우클릭해 **열기**를 선택하거나 터미널에서 `xattr -dr com.apple.quarantine ./quicmic`을 실행하세요.

### 소스코드에서 직접 빌드하기

[Rust 툴체인](https://rustup.rs/)이 필요합니다(`stable` 툴체인 기준).

```bash
git clone https://github.com/bIbE-code/QuicMic.git
cd QuicMic

# CLI 서버 빌드 (target/release/quicmic 또는 target/release/quicmic.exe)
cargo build --release

# Tauri 데스크톱 앱 실행 또는 릴리스 빌드
cargo run -p quicmic-desktop
cargo build -p quicmic-desktop --release
```

<details>
<summary><b>w64devkit으로 빌드하기</b> (MinGW-w64 / <code>x86_64-pc-windows-gnu</code> 툴체인)</summary>

Windows의 기본 Rust 설치는 **MSVC** 툴체인을 사용하며 추가 작업 없이 빌드됩니다. 대신 최신 **[w64devkit](https://github.com/skeeto/w64devkit)** 기반의 **`x86_64-pc-windows-gnu`** 툴체인으로 빌드하는 경우 링크 단계에서 다음과 같은 오류가 발생할 수 있습니다:

```text
error: linking with `cc` failed
  = note: ... cannot find -lgcc_eh
```

최신 w64devkit 빌드(GCC 16.x)에서는 unwinder가 `libgcc.a`에 통합되어 별도의 `libgcc_eh.a`를 포함하지 않지만, Rust의 gnu 타깃 링커는 여전히 해당 파일을 요구합니다. 아래와 같이 툴체인 라이브러리 디렉터리에 빈 `libgcc_eh.a` 스텁을 생성하면 해결됩니다(실제 unwinder는 `libgcc.a`에 있으므로 결과 바이너리 동작은 동일합니다):

```sh
# w64devkit 셸에서 실행하세요. 실제 libgcc.a 옆에 빈 스텁을 생성합니다.
ar rcs "$(dirname "$(gcc -print-libgcc-file-name)")/libgcc_eh.a"
```

이후 `cargo build`가 정상적으로 동작합니다. 이는 로컬 머신의 툴체인에 1회만 적용하면 되는 작업이며 저장소 파일은 수정할 필요가 없습니다. 자세한 배경은 [w64devkit#52](https://github.com/skeeto/w64devkit/issues/52)를 참고하세요.

</details>

---

## 🚀 사용 방법

1. 사용하기 전 PC에 가상 오디오 장치가 설치되어 있고 활성화되어 있는지 확인하세요.
2. **데스크톱 앱(`quicmic-desktop`)** 또는 **CLI(`quicmic`)** 를 실행하세요.
   - 데스크톱 앱: 실행 시 트레이(Windows) 또는 메뉴 바(macOS)에 아이콘이 나타나며 자동으로 서버가 시작되고 QR 코드, URL, PIN이 표시됩니다.
   - CLI: 터미널에서 `quicmic`을 실행하면 접속 URL, 6자리 PIN, QR 코드 배너가 출력됩니다.
    **주의**: CLI 환경의 경우, 터미널을 종료하는 경우, 프로그램도 종료됩니다.
3. 스마트폰에서 **QR 코드를 스캔**하거나 `https://<PC-IP>:8443` 주소로 접속한 뒤, 화면에 표시된 **6자리 PIN**을 입력하세요.
4. 마이크 버튼을 탭해 스트리밍을 시작합니다. 마이크 버튼을 길게 누르면 음소거됩니다.

### ⚠️ 브라우저 보안 경고

**최초 접속 시 브라우저 보안 경고가 표시됩니다.**

이는 정상적인 동작입니다. QuicMic는 LAN IP 환경에서 동작하기 위해 실행 시 메모리 내에서 **자체 서명된 TLS 인증서**를 생성합니다. 사설 IP에는 공인 인증서를 발급할 수 없으므로 초기 HTTPS 페이지 로드 시 브라우저 경고가 나타납니다.

- **Chrome:** **고급 → `<IP:포트>`(안전하지 않음)(으)로 이동**을 클릭하세요.
- **Safari:** **세부사항 보기 → 이 웹사이트 방문**을 클릭하세요.

> 실제 저지연 WebTransport 스트림 자체는 서버 인증서의 SHA-256 해시를 검증해 연결하므로 별도 경고 없이 암호화됩니다.

### 📱 iOS 18: WebTransport 기능 플래그 활성화

**iOS 18**에서는 WebTransport가 기본 비활성화 상태이므로 최초 1회 수동으로 켜야 합니다:

> **설정 → 앱 → Safari → 고급 → 기능 플래그(Feature Flags) → `WebTransport`** 활성화

활성화하지 않으면 QuicMic는 자동으로 **WebSocket** 전송으로 폴백합니다(지연 시간이 약간 증가할 수 있음). 이후 버전의 iOS에서는 WebTransport가 기본 활성화됩니다.

### 🎤 마이크 중단 처리 (전화, 다른 앱 접속)

통화를 수신하거나 다른 앱이 마이크를 점유하면 브라우저의 마이크 입력이 일시 중단될 수 있습니다. 단순히 브라우저를 백그라운드로 전환하는 경우에는 마이크가 계속 유지되지만, OS나 다른 앱이 마이크 권한을 가져간 뒤 해제하면 대부분의 경우 자동으로 복구됩니다.

QuicMic는 마이크가 끊겼는데도 스트리밍 중인 것처럼 동작하지 않습니다. 일시적 중단은 자체 복구를 시도하며, 마이크를 완전히 잃은 경우 깔끔하게 정지하고 안내를 표시하므로 마이크 버튼을 다시 탭해 재개할 수 있습니다. 또한 백그라운드에서 강제로 마이크를 다시 빼앗아 다른 앱 사용을 방해하지 않습니다.

> 화면을 어둡게 유지하면서 계속 스트리밍하려면 🔋 **Eco Mode**를 사용하세요(Screen Wake Lock 유지).

---

## 🖥️ 데스크톱 앱 (`quicmic-desktop`)

데스크톱 UI는 백그라운드에서 서버를 제어하며 창을 닫아도 시스템 트레이에 상주합니다.

- **연결(Connection) 탭**
  - 페어링용 QR 코드(SVG), 접속 URL, 6자리 PIN
  - 클라이언트 연결 상태·사용 중인 전송 방식(WebTransport/WebSocket)·오디오 장치 상태·버퍼(ms)·패킷 손실률·샘플레이트· VU 미터 표시
- **설정(Settings) 탭** (`Audio → Network → Appearance` 순서)
  - **Audio:** 출력 장치 선택/새로고침, Noise Gate, Gain, Latency Recovery
  - **Network:** 서버 포트, 바인딩 IP(비워 두면 LAN IP 자동 감지), 수동 **업데이트 확인** 버튼
  - **Appearance:** 언어 즉시 전환(English / 한국어)
  - 저장 시 YAML 설정 파일에 반영되며, 재시작이 필요한 항목(출력 장치, 포트, 바인딩 IP)을 바꾼 경우 상단에 재시작 배너가 표시됩니다.
- **로그(Logs) 탭**
  - 최근 최대 200개의 Core 로그를 실시간으로 확인하고 지울 수 있습니다.
- **트레이 메뉴 & OS 네이티브 창**
  - macOS에서는 메뉴 바 팝오버, Windows에서는 플로팅 창으로 동작합니다.
  - 트레이 우클릭 메뉴에서 UI 표시/숨기기, 서버 시작·중지·재시작, 앱 종료를 제어할 수 있습니다.

---

## 🎛️ 웹 클라이언트 제어

스마트폰 웹 페이지의 ⚙️ **설정** 패널에서 조절한 값은 서버/세션과 실시간으로 동기화됩니다:

- **Noise Gate** (`−100 dB Off … 0 dB`) — 지정한 임계값 이하의 작은 소음을 차단하며, 말끝이 끊기지 않도록 짧은 hold 시간을 적용합니다.
- **Gain** (`25% … 300%`, 기본 `100%`) — 입력 음량을 증폭하거나 감쇠합니다. 체감 음량 기준으로 동작하며(`200%`는 약 2배 크기), `100%`를 초과하면 슬라이더가 노란색→빨간색으로 바뀌고 실제 클리핑 발생 시 마이크 링이 빨갛게 깜빡입니다.
- **Latency Recovery** (`50 … 500 ms`, 기본 `150 ms`) — 서버 링 버퍼에 쌓인 오디오가 임계값을 넘으면 오래된 샘플을 즉시 건너뛰어 지연을 복구합니다. 유한 버퍼 특성상 *Off* 모드는 없으며 `500 ms`가 가장 완만한 설정입니다.
- **🔋 Eco Mode** — 화면을 검은 오버레이로 덮어 OLED 번인과 배터리 소모를 줄이고 Screen Wake Lock으로 스트리밍을 유지합니다(아이콘에 마우스를 올리면 설명 툴팁이 표시됩니다).
- **음소거 (Mute)** — 마이크 버튼을 길게 누르면 토글됩니다(Android 등 Vibration API 지원 기기에서는 진동 피드백 제공).
- **통계 표시** — 버퍼 지연(ms), 패킷 손실률(%), `Packets/s`(초당 패킷 수)를 실시간으로 확인할 수 있습니다.

---

## 🛠️ CLI 옵션

전체 옵션은 `quicmic -h`로 확인할 수 있으며, CLI 인자는 YAML 설정 파일보다 우선 적용됩니다(`기본값 < config.yaml < CLI`).

| 옵션 | 기본값 | 설명 |
| --- | --- | --- |
| `-p, --port <PORT>` | `8443` | HTTPS(TCP)와 WebTransport(UDP) 모두에 사용하는 포트 (`QUICMIC_PORT` 지원) |
| `-d, --device <NAME>` | OS 기본값 | 오디오 출력 장치 이름(대소문자 무시 부분 일치). Windows 기본: `CABLE Input`, macOS 기본: `BlackHole` (`QUICMIC_DEVICE` 지원) |
| `--list-devices` | — | 사용 가능한 오디오 출력 장치 목록을 출력하고 종료 |
| `--ip <IP>` | 자동 감지 | 자동 감지된 LAN IP 대신 사용할 IP 주소 직접 지정 (IPv6 지원) |
| `--pin <PIN>` | 랜덤 | 랜덤 6자리 대신 고정 페어링 PIN 지정 |
| `--noise-gate <DB>` | `-50` | 초기 Noise Gate 임계값(`-100` Off ~ `0` dB) |
| `--gain <VALUE>` | `1.0` | 초기 선형 Gain 배율(`0.1` ~ `6.3`, 예: `3.16` = 웹 UI `200%`) |
| `--latency-threshold <MS>` | `150` | 초기 Latency Recovery 임계값(`50` ~ `500` ms) |
| `--config <PATH>` | OS 설정 경로 | YAML 설정 파일 경로 지정 (`QUICMIC_CONFIG` 지원. 기본: `%APPDATA%\QuicMic\config.yaml` / `~/Library/Application Support/QuicMic/config.yaml`) |
| `--lang <LANG>` | `en` | 표시 언어 강제 지정 (`en` 또는 `ko`, `QUICMIC_LANG` 지원) |
| `--dump-certs` | — | 디버깅용 자체 서명 인증서/키를 `certs/` 디렉터리에 저장 |
| `--no-update-check` | — | 시작 시 업데이트 확인 비활성화(하위 호환용; 현재 기본값이 비활성화 상태, `QUICMIC_NO_UPDATE_CHECK` 지원) |
| `-h, --help` / `-V, --version` | — | 도움말 / 버전 출력 |

장치 이름을 먼저 확인하고 지정하는 예시는 다음과 같습니다:

```bash
quicmic --list-devices
quicmic --device "CABLE Input"
```

---

## 🎨 웹 UI 커스터마이징

웹 에셋(HTML/CSS/JS)은 바이너리에 내장되어 있지만, **재컴파일 없이** 실행 파일 옆에 `web/` 디렉터리를 만들어 파일을 덮어쓸 수 있습니다. 해당 파일이 있으면 디스크의 파일을 우선 제공하고, 없으면 내장된 사본을 사용합니다.

```text
quicmic.exe
web/
├── index.html
├── style.css
├── app.js
└── worklet.js
```

웹 에셋은 콘텐츠 기반 `ETag`와 `Cache-Control: no-cache`로 제공되므로 수정 후 브라우저를 새로고침하면 즉시 반영됩니다. 이 저장소의 [`web/`](web/) 디렉터리를 기반으로 수정해 보세요.

---

## 🌐 지원 브라우저

| 브라우저 | 전송 방식 |
| --- | --- |
| iOS Safari (주요 타깃) | WebTransport ([iOS 18 플래그 설정](#-ios-18-webtransport-기능-플래그-활성화) 참고), 미지원 시 WebSocket 폴백 |
| Android Chrome / Chromium | WebTransport |
| Desktop Chrome / Edge | WebTransport |
| Desktop Firefox (114+) | WebTransport |
| 구형 브라우저 / WebTransport 미지원 환경 | WebSocket 폴백 |

QuicMic는 항상 WebTransport 연결을 먼저 시도하고, 브라우저 미지원 또는 UDP 차단 시 자동으로 WebSocket으로 폴백합니다.

---

## 📊 리소스 사용량

QuicMic는 오디오 핫 패스에서 락(lock)과 패킷당 동적 할당을 배제하고, 유휴 대기 중에는 CPU를 거의 사용하지 않도록 설계되었습니다.

![Process Explorer resource usage](assets/resource-usage.png)

> Windows 11 (25H2), Intel Core i7-11800H 환경에서 CLI 빌드를 `--no-update-check`로 실행하여 스트리밍 중 Sysinternals **Process Explorer**로 측정한 결과입니다.

---

## 🩺 문제 해결

**페이지가 열리지 않거나 스마트폰이 연결되지 않을 때**

- PC와 스마트폰이 **동일한 네트워크**에 있는지 확인하세요. 일부 게스트 Wi-Fi나 공유기의 "AP 격리 / 클라이언트 격리" 기능은 기기 간 통신을 차단합니다.
- **방화벽 / 백신 소프트웨어:** 첫 실행 시 **Windows Defender 방화벽** 프롬프트에서 QuicMic를 허용하세요(최소 *개인 네트워크* 허용). 일부 서드파티 보안 프로그램(**ESET**, Norton, Kaspersky 등)은 별도 알림 없이 포트를 차단할 수 있으므로, 보안 소프트웨어에서 QuicMic 또는 인바운드 **TCP 및 UDP `8443` 포트**(또는 지정한 `--port`)를 허용하세요.
- **VPN / 프록시 TUN 어댑터 자동 제외:** QuicMic는 fake-ip 모드의 프록시 TUN 어댑터(mihomo/Clash, sing-box, Surge 등 기본 `198.18.0.0/15` 대역)가 잡는 가상 주소를 건너뛰고 실제 LAN IP를 선택합니다. 특수한 네트워크 구성으로 IP 감지가 잘못된다면 `--ip <LAN-IP>`(CLI) 또는 설정의 바인딩 IP로 직접 지정하세요.

**연결은 되지만 전송 방식이 `WebTransport` 대신 `WebSocket`으로 표시될 때**

- 정상적인 폴백 동작입니다. 브라우저가 WebTransport를 지원하지 않거나 네트워크/방화벽에서 UDP가 차단된 경우 TCP 기반 WebSocket으로 자동 연결됩니다. **iOS 18**에서는 상단의 Safari WebTransport 기능 플래그를 켜면 더 낮은 지연으로 동작합니다.

**브라우저에 "연결이 안전하지 않음" 경고가 뜰 때**

- 자체 서명 인증서를 사용하기 때문에 발생하는 정상 경고입니다(상단 안내 참고). Chrome은 **고급 → 이동**, Safari는 **세부사항 보기 → 이 웹사이트 방문**을 진행하세요.

**연결되었는데 Discord/OBS 등에 소리가 들어가지 않을 때**

- 대상 앱의 마이크 입력 장치로 가상 장치의 출력(예: Windows의 **`CABLE Output`**, macOS의 **`BlackHole 2ch`**)이 선택되어 있는지 확인하세요. CLI에서 `quicmic --list-devices`를 실행하거나 데스크톱 설정의 오디오 출력 장치 목록을 확인할 수 있습니다.

**소리가 끊기거나 지연이 심할 때**

- 대부분 Wi-Fi 혼잡이 원인입니다. **5 GHz** 대역에 연결하고 공유기 가까이에서 사용해 보세요. 웹 클라이언트 설정의 **Latency Recovery** 값을 조정하는 것도 도움이 됩니다.

**내 목소리가 PC 스피커나 TV에서 그대로 들릴 때 (하울링/에코)**

- 가상 마이크 출력은 물리 스피커로 재생되지 않아야 합니다:
  - **Windows:** 소리 설정 → 녹음 탭 → `CABLE Output` 속성 → 수신 대기 탭에서 **"이 장치로 듣기"** 체크를 해제하세요.
  - **macOS:** QuicMic의 출력 대상이 스피커가 아닌 `BlackHole`인지, 그리고 대상 앱의 입력 모니터링이 스피커로 출력되고 있지 않은지 확인하세요.

---

## 🔐 보안 참고 사항

- 페어링에는 무작위 **6자리 PIN**을 사용하며, **동일 클라이언트 IP 기준** 5회 연속 실패 시 30초 동안 잠깁니다.
- PIN과 세션 토큰은 타이밍 공격을 막기 위해 **constant-time 비교**로 검증합니다.
- 상태를 변경하는 API 요청은 서버 호스트와 `Origin` 헤더가 일치하는지 검증해 교차 사이트 요청을 차단합니다.
- 동시에 **하나의 클라이언트**만 스트리밍할 수 있도록 제한합니다.
- TLS 인증서는 실행마다 메모리 내에서 **자체 서명·단기 만료(14일)** 방식으로 생성됩니다. QuicMic는 공용 인터넷이 아닌 **신뢰할 수 있는 로컬 네트워크(LAN)** 환경용으로 설계되었습니다.

---

## 🔄 업데이트 확인 및 개인정보

- **자동 업데이트 확인 비활성화:** 시작 시 자동 GitHub 버전 확인은 활성화 되어있지 않습니다. 데스크톱 앱에서는 시작 시 자동 확인을 수행하지 않습니다.
- **수동 업데이트 확인:** 데스크톱 앱의 **설정 → 네트워크 → 업데이트 확인** 버튼을 누르면 `https://github.com/bIbE-code/QuicMic/releases/latest`로 단일 HTTPS 요청을 보내 리다이렉트 `Location` 헤더만 읽습니다. **응답 본문, JSON 파싱, 텔레메트리는 전혀 사용하지 않으며**, 일반 HTTPS 요청 시 GitHub 서버에 전달되는 접속 IP 외에는 어떤 정보도 수집·전송하지 않습니다.

---

## 🧑‍💻 개발 및 검증

아키텍처, 오디오 파이프라인, 불변 제약 사항 및 세부 설계 내용은 [`AGENTS.md`](AGENTS.md)를 참고하세요.

---

## 📄 라이선스

**GNU General Public License v3.0 or later** 라이선스를 따릅니다. 자세한 내용은 [`LICENSE.md`](LICENSE.md)를 참고하세요.

- 이 저장소는 Fix3dll/QuicMic을 포크하여 생성되었습니다. 연결은 전부 QuicMic를 기반으로 구현되었으며, 일부 사용성 개선과 오디오 전처리 파이프라인 등을 추가하였습니다.

- 이 저장소는 rikorose/deepfilternet를 경량 노이즈 제거기능에 사용합니다.

```bibtex
@inproceedings{schroeter2022deepfilternet,
  title={{DeepFilterNet}: A Low Complexity Speech Enhancement Framework for Full-Band Audio based on Deep Filtering}, 
  author = {Schröter, Hendrik and Escalante-B., Alberto N. and Rosenkranz, Tobias and Maier, Andreas},
  booktitle={ICASSP 2022 IEEE International Conference on Acoustics, Speech and Signal Processing (ICASSP)},
  year={2022},
  organization={IEEE}
}

@inproceedings{schroeter2023deepfilternet3,
  title = {{DeepFilterNet}: Perceptually Motivated Real-Time Speech Enhancement},
  author = {Schröter, Hendrik and Rosenkranz, Tobias and Escalante-B., Alberto N. and Maier, Andreas},
  booktitle={INTERSPEECH},
  year = {2023},
}
```
