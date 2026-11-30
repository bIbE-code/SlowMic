# SlowMic

## 개요
 
> 이 저장소는 [Fix3dll/QuicMic](https://github.com/Fix3dll/QuicMic)을 포크하여 제작되었습니다. 핵심 네트워크 전송 및 오디오 스트리밍 구조는 QuicMic을 기반으로 하며, 개인 사용 환경에 맞추어 UI 기반 사용성 개선과 실시간 오디오 전처리 파이프라인을 추가했습니다. 훌륭한 프로젝트를 공유해주신 원작자분께 감사드립니다.

> This repository is forked from [Fix3dll/QuicMic](https://github.com/Fix3dll/QuicMic). The core network transport and audio streaming architecture are fully powered by QuicMic, with a GUI wrapper and a real-time audio preprocessing pipeline added for personal use. Huge thanks to the original author for sharing such a great project!

모바일 디바이스의 마이크 품질은 상당히 높습니다. 하지만, 게이머들은 여전히 불편하고 + 비싸고 + 음질은 떨어지는 헤드폰을 주로 사용하거나, 비싸디 비싼 마이크를 책상에 매달아야만 합니다. 이에, 노트북, 태블릿부터 스마트폰까지. (마찬가지로 비싼) 모바일 장치를 마이크로서 사용할 수 있는 선택지를 추가했습니다.

---

장점 1. 연결성
Wi - Fi 연결 상황에서 약 20ms 수준의 지연을 보입니다. (환경에 따라 매우 크게 다름)
usb 연결 상황에서 오히려 추가된 지연을 보일 수 있습니다. (불안정한 네트워크 환경을 위한 옵션입니다)

장점 2. 무설치
마이크로 활용하고자 하는 클라이언트 장치는 모두 무설치로 사용 가능합니다! 음성은 WebTranport(QUIC/UDP)를 사용해 전송되며, 브라우저에서 웹페이지를 접속하는것 만으로도 사용이 가능합니다.
호스트 또한 단일 바이너리로 배포되는 프로그램이며, 기본적으로 무설치에 가깝습니다. 다만, 가상오디오장치 추가를 위한 외부 프로그램 (Windows : VB-cable, Virtual Audio Cable, Voicemeter - Banana / macOS : Blackhole)를 설치할 필요가 있습니다. VB-cable을 추천드리며, 가상 스테레오 등을 이용한 완전 무설치 세팅법도 제공해드립니다.

장점 3. 고성능
원본 QuicMic는 CPU 점유율 0% 수준을 지향했습니다. UI 등을 추가함으로서 프로세스가 많아져 사양이 올라갔지만, 벤치마크 기준, ~% 수준의 점유율을 보입니다.

장점 3. 보정
여러 선택지를 드립니다. 기본적으로 가상 오디오 장치를 사용하므로, 원본 PCM음성을 바로 RTX-Voice, RNN-Noise와 같은 검증된 파이프라인을 사용할 수 있으며, 더 느리게 만드는 소음 제거 파이프라인도 선택 가능합니다.
> 하이패스 필터 -> DeepFilterNet3 LL -> sonora/aec3 -> EQ 조합이며, 여러 구성요소를 직접 세팅할 수 있습니다. 이상적인 경우, 15ms 이하의 지연을 측정할 수 있었습니다.

---

단점 1. 보안 경고
브라우저 연결 시, 보안 경고가 표시됩니다. LAN 네트워크를 통해 접속하는 브라우저가 가지는 치명적인 약점으로, 신뢰를 추가할 수 있는 방법이 존재하지 않아, 브라우저가 보안 경고를 표시합니다. 원본 앱은 오픈소스로 검증된 빌드를 제공해드립니다.
다만, **PC방 등 공용 PC등에서 변조된 앱** 등이 존재할 수 있으며, **공식 릴리즈만을 신뢰**해야합니다. **취약점 등 제보는 환영합니다.**

단점 2. 지연
무선 연결이며, 완전히 하드웨어에 접근하지 못하므로, 지연이 발생합니다. 안정적이지 않은 네트워크 환경에서 지연이 크게 (수십~수백ms)로 발생하며, 지연을 제거하는 동작이 목소리의 찢어짐 등을 발생시킬 수 있습니다. 이 경우, 권장 네트워크 설정을 참고할 수 있습니다.

---
## 변경점

Fix3dll/QuicMic의 다음 부분을 변경하였습니다.

1. Linux 지원 제거 : 리눅스 환경에서는 개선할 필요를 느끼지 못했습니다. Fix3dll/QuicMic를 사용하세요.
2. UI환경 추가 : UI 환경을 추가했습니다. UMDAB-WM을 실행하면 창을 종료해도 연결은 계속됩니다.
3. CLI환경 제거 : CLI 환경과 실행 인자들을 제거하였습니다.
4. 설정 저장 추가 : 유저의 컨픽(입력 관련 설정)을 저장하는 기능을 추가하였습니다.
5. 한국어 지원 추가 : 한국어를 지원합니다.
6. 오디오 전처리 파이프라인 제공 : 오디오 전처리 파이프라인을 제공합니다. (Lite는 UI만을 제공합니다.)
7. 이외 자잘한 변경점

## 사용 방법

### LAN 환경

기본적으로 LAN 환경에서 동작합니다. 접속 지점은 인터넷에 공개되지 않습니다. LAN 환경에 따라 접속이 불가능할 수 있으며, 이 경우, USB를 통한 연결을 진행해주시길 바랍니다.

### 가상 오디오 장치

UMDAB-WM은 가상 오디오 장치로 사운드를 출력하며, 사용중인 프로그램에서 입력 소스를 가상 오디오 장치를 설정하면 입력됩니다.
대중적으로 사용되는 가상 오디오 장치입니다.

Windows : VB-cable, VB-Banana, Virtual Audio Cable Lite
macOS : BlackHole

설치 후, 작동여부를 확인하세요. 출력기기, 입력기기에서 가상 오디오 장치가 표시되면 사용이 가능합니다.

### 릴리즈 바이너리

[Releases](https://github.com/bIbE-code/UMDAB-WM/releases) 페이지에서 OS에 적합한 빌드를 선택하고, 다운로드 하세요. Windows(ARM64, x64), macOS(Intel, Apple Silicon) 총 4가지 옵션이 있습니다.
다운로드 받고, 압축을 풀어 실행할 수 있습니다.

### 실행

1. UMDAB-WM을 실행하세요. 자동적으로 서버가 실행됩니다.
2. QR코드, URL, PIN이 표시됩니다. 접속하고자 하는 클라이언트에서 QR 코드 혹은 URL을 브라우저에 입력하여 접속하세요.
		*주의* : 브라우저 보안 경고가 표시됩니다. 이는 공인되지 않은 보안연결을 사용하기 때문이며, 그대로 연결하면 됩니다.
3. 브라우저에서 PIN을 입력합니다.
4. 마이크 버튼을 눌러 마이크 입력을 시작합니다. 브라우저에서 마이크 권한을 요청합니다.

### 브라우저 보안 경고

브라우저에서 마이크를 사용하기 위해서는 보안 연결을 요구합니다.
UMDAB-WM은 자체 서명된 인증서를 생성합니다. 다만, 이 인증서는 공인CA가 발급한 인증서가 아니기에, 보안경고를 표시합니다.
**LAN 환경에서는 공인된 인증서를 통한 접속이 까다롭습니다**. 이를 피하기 위해서는 네이티브 앱이 필요합니다.

- **Chrome:** **고급 → `<IP:포트>`(안전하지 않음)(으)로 이동**을 클릭하세요.
- **Safari:** **세부사항 보기 → 이 웹사이트 방문**을 클릭하세요.

### 마이크 동작

다른 앱 (전화, siri 등)이 마이크를 점유한 경우, 마이크 입력이 중단될 수 있습니다. 단순히 브라우저를 백그라운드에 두는 경우에는 마이크 동작이 중단되지는 않습니다만, OS, 브라우저의 동작에 따라 다를 수 있습니다. 대부분의 경우, 브라우저가 마이크 신호를 입력받으면 다시 입력이 시작됩니다.

완전히 마이크 연결을 상실한 경우, 다시 마이크 버튼을 눌러 연결할 수 있습니다.

### 마이크 제어
스마트폰 웹 페이지의 ⚙️ **설정** 패널에서 조절한 값은 서버/세션과 실시간으로 동기화됩니다

- **Noise Gate** (`−100 dB Off … 0 dB`) — 지정한 임계값 이하의 작은 소음을 차단합니다. 말끝이 끊기지 않도록 짧은 hold 시간을 적용합니다.
- **Gain** (`25% … 300%`, 기본 `100%`) — 입력 음량을 증폭하거나 감쇠합니다. 체감 음량 기준으로 동작하며(`200%`는 약 2배 크기), `100%`를 초과하면 슬라이더가 노란색→빨간색으로 바뀌고 실제 클리핑 발생 시 마이크 링이 빨갛게 깜빡입니다.
- **Latency Recovery** (`50 … 500 ms`, 기본 `150 ms`) — 서버쪽 버퍼에 쌓인 오디오가 임계값을 넘으면 오래된 샘플을 즉시 건너뛰어 지연을 복구합니다. 유한한 버퍼 특성상 *Off* 모드는 없으며 `500 ms`가 가장 완만한 설정입니다. 네트워크 입력이 불안정할 경우, 이 때문에 음성이 자주 끊길 수 있습니다.
- **🔋 Eco Mode** — 화면을 검은 오버레이로 덮고 스트리밍을 유지합니다. (실제로 화면이 꺼지지 않습니다)
- **음소거 (Mute)** — 마이크 버튼을 길게 누르면 토글됩니다.


## 🎨 웹 UI 커스터마이징

웹 에셋(HTML/CSS/JS)는 바이너리에 내장되어 있지만, 재컴파일 없이, 실행 파일과 같은 폴더에 `web/` 디렉터리를 만들어 파일을 덮어쓸 수 있습니다. 해당 파일이 있는 경우, 디스크의 파일을 제공하고, 없는 경우 기본 제공된 사본을 사용합니다.

```text

quicmic.exe

web/

├── index.html

├── style.css

├── app.js

└── worklet.js

```


웹 에셋은 콘텐츠 기반 `ETag`와 `Cache-Control: no-cache`로 제공되므로 수정 후 브라우저를 새로고침하면 즉시 반영됩니다. 이 저장소의 [`web/`](web/) 디렉터리를 기반으로 수정해 보세요.
다양한 웹브라우저 테마들은 [custom_web](https://github.com/bIbE-code/quicmic/more_web) 폴더에서 확인할 수 있습니다.


## 지원 브라우저

| 브라우저                          | 전송 방식        |
| ----------------------------- | ------------ |
| iOS Safari (주요 타깃)            | WebTransport |
| Android Chrome / Chromium     | WebTransport |
| Desktop Chrome / Edge         | WebTransport |
| Desktop Firefox (114+)        | WebTransport |
| 구형 브라우저 / WebTransport 미지원 환경 | WebSocket 폴백 |
> **설정 → 앱 → Safari → 고급 → 기능 플래그(Feature Flags) → `WebTransport`** 활성화해야 WebTransport를 사용할 수 있습니다


---
## 문제 해결

**페이지가 열리지 않거나 스마트폰이 연결되지 않을 때**

- PC와 클라이언트가 **동일 네트워크**에 접속했는지 확인하세요. 일부 네트워크 환경에서 LAN 연결도 차단될 수 있습니다.

- **방화벽/백신 소프트웨어**: 첫 실행 시, **macOS의 인증되지 않은 개발자**의 앱을 신뢰하거나, **Windows Defender 방화벽 경고**에서 QuicMic를 허용해야 합니다. (*개인 네트워크*허용이 필요합니다.) 일부 서드파티 보안 프로그램은 포트를 차단할  수 있습니다. 보안 소프트웨어에서 프로그램을 허용하거나, `8443`포트에 대한 접근을 허용하세요. 이외 화이트리스트 포트를 직접 이용할 수도 있습니다.

- **VPN / 프록시 TUN 어댑터 자동 제외:** UMDAB-WM은 fake-ip 모드의 프록시 TUN 어댑터(mihomo/Clash, sing-box, Surge 등 기본 `198.18.0.0/15` 대역)가 잡는 가상 주소를 건너뛰고 실제 LAN IP를 선택합니다. 특수한 네트워크 구성으로 IP 감지가 잘못된다면 설정의 바인딩 IP로 IP를 직접 지정하세요.

 
**연결은 되지만 전송 방식이 `WebTransport` 대신 `WebSocket`으로 표시될 때**
 
- 정상적인 동작입니다. 브라우저가 WebTransport를 지원하지 않거나 네트워크/방화벽에서 UDP가 차단된 경우 TCP 기반 WebSocket으로 자동 연결되며, 지연이 증가합니다. **iOS 18**에서는 상단의 Safari WebTransport 기능 플래그를 켜면 더 낮은 지연으로 동작합니다.

 
**브라우저에 "연결이 안전하지 않음" 경고가 뜰 때**
 
- 자체 서명 인증서를 사용하기 때문에 발생하는 정상 경고입니다(상단 안내 참고). Chrome은 **고급 → 이동**, Safari는 **세부사항 보기 → 이 웹사이트 방문**을 진행하세요.

 
**연결되었는데 Discord/OBS 등에 소리가 들어가지 않을 때**
 
1. UMDAB-WM의 출력 설정을 확인하세요. 가상 드라이버을 출력장치로 설정하였는지, VU 미터를 통해 정상적으로 입력이 인식되는지 확인하세요.
2. 대상 앱의 마이크 입력 장치로 가상 장치의 출력(예: Windows의 **`CABLE Output`**, macOS의 **`BlackHole 2ch`**)이 선택되어 있는지 확인하세요.
 
**소리가 끊기거나 지연이 심할 때**
 
- 대부분 Wi-Fi 혼잡이 원인입니다. **5 GHz** 대역에 연결하고 공유기 가까이에서 사용해 보세요. 웹 클라이언트 설정의 **Latency Recovery** 값을 조정하는 것도 도움이 됩니다.

 
**내 목소리가 PC 스피커나 TV에서 그대로 들릴 때 (하울링/에코)**
 
- 가상 마이크 출력은 물리 스피커로 재생되지 않아야 합니다:

- **Windows:** 소리 설정 → 녹음 → `CABLE Output` 속성 → 수신 대기 탭에서 **"이 장치로 듣기"** 체크를 해제하세요.

- **macOS:** QuicMic의 출력 대상이 스피커가 아닌 `BlackHole`인지, 그리고 대상 앱의 입력 모니터링이 스피커로 출력되고 있지 않은지 확인하세요.

 
---

## 이외 알림

### 보안
- 페어링은 무작위의 6자리 핀을 생성하며, IP당 5회 실패 시, 30초간 입력 시도가 불가능합니다.
- 하나의 클라이언트만이 연결이 가능합니다.
- TLS 인증서 (공인되지 않음)의 유효기간은 14일입니다.

### 업데이트 확인
- 업데이트 자동 확인 기능을 제거했습니다. 수동으로 확인해야 업데이트를 확인할 수 있습니다.
- 수동으로 확인하면 버전이 있는지만 확인할 수 있습니다.

### 아키텍처 관련
- AGENTS.md를 참조하세요

## 라이선스
 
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

