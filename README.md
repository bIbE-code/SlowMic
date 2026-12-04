<div align="center">
  <a>
    <img
      src="./assets/icons/slowmic_icon.png"
      alt="slowmic_icon"
      height="128">
  </a>
</div>

<div align="center">
  <h3>
	<b>
	  SlowMic
	</b>
  </h3>
  <h4>
    <b>
	  Use Mobile Devices as PC Microphone
	</b>
</div>

</br>

> This repository is forked from [Fix3dll/QuicMic](https://github.com/Fix3dll/QuicMic). The audio streaming architecture are fully powered by QuicMic, with a GUI wrapper and a real-time audio preprocessing pipeline added for personal use.

> 이 저장소는 [Fix3dll/QuicMic](https://github.com/Fix3dll/QuicMic)을 포크하여 제작되었습니다. 오디오 스트리밍은 QuicMic을 기반으로 하며, 개인 사용 환경에 맞추어 UI 기반 사용성 개선과 실시간 오디오 전처리 파이프라인을 추가한 변형입니다.

</br>

- 무선이면서 저지연

- 저사양이라 고성능

- 노이즈 감소

</br>

마이크 없는 게이머들을 위해서. 실행하고, 모바일 기기에서 웹브라우저에 접속하는것 만으로 마이크를 PC에서 사용할 수 있습니다.

</br>

---

</br>

## 사용 방법

<br>

### 준비물

다음 요소들이 필요합니다.

<br>

#### 1. 랜 네트워크 환경

> [!NOTE]  
> Windows 기준, 네트워크 설정이 *개인* 네트워크여야 자동적으로 연결이 구성됩니다.

가정용 LAN 네트워크에서 가장 적합합니다.    
연결이 불가능할때, [문제 해결](#문제-해결)의 네트워크 관련 문서를 참고해주세요.

</br>

#### 2. SlowMic 및 SlowMic Lite

[Releases](https://github.com/bIbE-code/UMDAB-WM/releases) 에서 최신 릴리즈를 다운로드 받으세요.


Lite 버전에는 보정 파이프라인만 제거되어있습니다.  
필요하지 않거나 Discord의 Krisp, RTX Voice 등 훌륭한 대안을 원한다면 Lite 버전을 추천드립니다.
(**현재 Lite 버전만이 제공중입니다**)

</br>

#### 3. 가상 오디오 장치

> [!TIP]  
> 가상 오디오 장치가 설치되어야 마이크 입력에 사용될 수 있습니다.

OS마다 적절한 가상 오디오 장치를 사용해야 합니다.

<details>
<summary>Windows</summary>

추천드리는 가상 오디오 장치는 다음과 같습니다.

- VB-cable

- Virtual Audio Cable Lite

보이스미터 바나나 등, 이외 라우팅이 가능한 다른 가상 오디오 장치를 사용하는 경우에도 사용이 가능합니다. 각자 공식 홈페이지(Virtual Cables는 MS Store에 있습니다)에서 다운로드 및 설치하세요.

<span style="color: gray;">가상 오디오 드라이버 설치 후, 재부팅이 필요할 수 있습니다.</span>
<span style="color: gray;">VB-cable은 재부팅 없이 동작했습니다. 다만, 환경에 따라 다를 수 있습니다.</span>

</details>

<details>
<summary>macOS</summary>
추천드리는 가상 오디오 장치는 **BlackHole**입니다.

이외, 라우팅이 가능한 다른 가상 오디오 장치를 사용하는 경우에도 사용이 가능합니다.  
BlackHole Github 또는, Homebrew를 통해 설치할 수 있습니다.

<span style="color: gray;">가상 오디오 드라이버 설치 후, 재부팅이 필요할 수 있습니다.</span>

</details>

</br>

#### 4. 최신 브라우저


> [!NOTE]  
> 각종 권한 문제가 발생합니다. 꼭 브라우저 앱의 마이크 권한과 웹사이트의 마이크 권한 모두 확인해주세요.

WebTransport 연결을 위해서 모바일 기기는 최신 브라우저를 사용하여야 합니다.  
다음은 WebTransport를 지원하는 브라우저입니다.

- **Safari**

- **Chrome / Chromium**

- **Firefox**

<span style="color: gray;">
Safari (iOS, iPadOS) : iOS 18 이후 WebTransport 지원 (iOS 18은 문제 해결을 참조)
</span>  

<span style="color: gray;">
Safari (macOS) : macOS Tahoe 이후 WebTransport 지원
</span>  

<span style="color: gray;">
Chrome / Chromium : 97버전 이후 WebTransport 지원
</span>  

<span style="color: gray;"> 
Firefox : 114버전 이후 WebTransport 지원
</span>  

</br>

#### 권장 환경

권장 및 테스트 된 환경입니다.

- 호스트 운영체제  
Windows 11 (26H2) 또는 macOS 27

- 네트워크  
PC 랜카드 핫스팟 (5Ghz 또는 6Ghz) <-> 클라이언트 Wi - Fi 연결  
<span style="color: gray;"> 
강력한 와이파이 암호로 장치를 보호할 필요가 있습니다.
</span>  
- 클라이언트 장치  
macOS 27 (Safari 및 Chrome 브라우저), iOS 및 iPadOS 27 (Safari 및 Chrome 브라우저)

<br>

---

### 사용하기

준비되었다면, 바로 사용이 가능합니다.

</br>

#### 1. 실행

SlowMic를 실행합니다.

<details>
<summary>⚠️ *보안 경고가 표시됩니다.</summary>
<br>
Windows : UAC 경고가 표시됩니다<br>
macOS : 앱이 차단됩니다<br>
</br>
앱이 서명되어있지 않아 발생하는 문제입니다.<br>
macOS의 경우, 1회 실행한 뒤 차단을 확인하고, 좌측 상단 Apple 메뉴() > 시스템 설정 > 개인 정보 보호 및 보안으로 이동해 아래로 스크롤한 뒤, 보안 항목에서 해당 앱 옆의 무시하고 열기(또는 그래도 열기)를 클릭하고 암호를 입력해야 사용할 수 있습니다.
</span>  

</details>

<br>

#### 2. 접속

표시된 주소에 **클라이언트** 단말기에서 접속합니다.

**QR**코드를 사용해 접속하거나, 직접 URL창에 주소(`https://ip주소:포트`)를 입력하여 접속 가능합니다.

<details>
<summary>⚠️ *보안 경고가 표시됩니다.</summary>
<br>
Chrome : 고급 → IP:포트(안전하지 않음)(으)로 이동을 클릭하세요.<br>
Safari : 세부사항 보기 → 이 웹사이트 방문**을 클릭하세요.<br>
</br>
<span style="color: gray;"> 
브라우저는 마이크 사용과 WebTransport 사용에 TLS 연결을 요구합니다.<br>
이에, 호스트는 인증서를 생성하여 클라이언트 브라우저와 연결합니다.<br>
</br>
다만, 생성된 인증서는 *공인된 인증서가 아닙니다.*<br>
랜 환경에서는 웹사이트에서 사용되는 공인된 인증서를 사용하기 까다로우며, 이를 위해서는 '특정 도메인'에 접근하거나, 기기에 루트 인증서를 설치해야 합니다. 두 방향 아직 제공할 생각을 하고 있지 않습니다.<br>
<br>
공인된 인증서가 있는 페이지에 접근하지 않기에, 브라우저는 보안 경고를 표시합니다.<br>
이는 허용된 동작이지만, 보안을 위해 원본 릴리즈만을 신뢰하거나 직접 코드를 검토하고 빌드할 수 있습니다.
</span>  

</details>

<br>

#### 3. 마이크 활성화

웹 페이지가 표시되었다면 `🎙️` 버튼을 눌러 마이크 스트리밍을 시작하세요.  
웹 브라우저는 마이크 권한 접근을 요청하고, 동의를 받습니다.

<span style="color: gray;"> 
웹 브라우저의 마이크 권한을 설정해야 할 수 있습니다.<br>
각 기기별 설정 앱에서 브라우저 앱 -> 권한 -> 마이크 녹음 등의 권한을 활성화 하세요.
</span>

<br>

#### 4. 마이크 입력 확인

1. 앱의 UI에 표시되는 볼륨 미터를 통해 입력을 확인하세요

2. 마이크 출력이 가상 오디오 장치로 되어있는지 확인하세요

3. 가상 오디오 장치의 입력이 정상적인지 확인하세요

4. 마이크를 사용하려는 프로그램의 마이크 혹은 입력장치가 가상 오디오 장치인지 확인하세요.

</br>

#### 5. 사용하기

**마이크 제어**  

- **Noise Gate**  
지정한 값 이하의 작은 소음은 차단합니다.

- **Gain**  
입력 음량을 증폭하거나 감쇠합니다. (`200%`는 약 2배 크기)  
실제 클리핑 발생 시 마이크 링이 빨갛게 깜빡입니다.

- **Latency Recovery**  
서버쪽 버퍼에 쌓인 오디오가 임계값을 넘으면 오래된 값을 즉시 건너뛰어 지연을 복구합니다.  
지연율을 낮게 유지할 수 있지만, 음성이 자주 소음을 내며 끊길 수 있습니다.

- **Eco Mode**  
**화면을 끄지 않고** 검은 오버레이로 덮고 스트리밍을 유지합니다.

- **음소거 (Mute)**  
마이크 버튼을 길게 누르면 토글됩니다.

<br>

---

<br>

### USB 또는 다른 이더넷 연결 사용하기

> [!NOTE]  
> 연결이 자주 끊기거나, 특수한 이더넷 환경으로 접속이 불가능할때 사용 가능한 대안입니다.

<br>
USB 연결이 아니더라도, 호스트와 클라이언트의 인터넷 연결을 구성할 수 있는 더 안정적인 방법 (블루투스를 통한 테더링, LAN 카드를 통한 이더넷 구성, Thunderbolt 등 이더넷 통신을 지원하는 프로토콜)을 통해 연결할 수 있습니다. 이 문서에서는 가장 대중적이면서 안정적인 USB 연결을 기준으로 설명드립니다.

<br>

<details>
<summary> &nbsp;🚨 조건 확인하기</summary>
<br>
USB 테더링을 사용합니다.

USB 테더링이 가능한 조건

- Android 기기 <-> Windows  -  (주의 : usb 테더링을 지원하는 android 기기여야 합니다)

- iOS 기기 <-> macOS  -  (주의 : 이 경우, 대부분 안정적인 무선 테더링 연결이 가능합니다)

- iPadOS 기기 <-> macOS  -  (주의 : 셀룰러 지원 모델이어야 하며, 이 경우에도 대부분 안정적인 무선 테더링 연결이 가능합니다)

- iOS, iPadOS 기기 <-> Windows  -  (주의 : 프로그램 설치가 필요합니다)

- macOS <-> Windows 또는 Windows <->macOS  -  (주의 : USB4를 통한 연결입니다)

<span style="color: gray;">
macOS에서는 usb 테더링에서 사용하는 RNDIS를 제공하지 않으므로, 정식 지원되지 않습니다.
</span>
</details>

<details>
<summary>Android 기기 - Windows 연결하기</summary>
<br>
(Samsung Galaxy 기기)</br>
1. 설정 앱에 들어갑니다.<br>
2. 연결 메뉴에 들어갑니다.<br>
3. 모바일 핫스팟 및 테더링에 들어갑니다.<br>
4. USB 테더링을 활성화 합니다.<br>
5. 각 기기를 usb로 연결하고, 접근에 동의합니다.
</details>

<details>
<summary>iOS, iPadOS 기기 - macOS 연결하기</summary>
<br>
1. 각 기기를 usb로 연결하고, 신뢰 버튼을 누릅니다.
</details>

<details>
<summary>iOS, iPadOS 기기 - Windows 연결하기</summary>
<br>
1. Apple 기기 혹은 iTunes 앱을 설치합니다. (Microsoft Store에서 설치 가능합니다)<br>
2. 각 기기를 usb로 연결하고, 신뢰 버튼을 누릅니다.
</details>

<details>
<summary>macOS - Windows 연결하기</summary>
<br>
양 쪽 모두에 Thunderbolt 3 이상 혹은 USB 4를 지원하는 USB 포트 및 Thunderbolt 3 이상 및 혹은 USB 4를 지원하는 케이블이 필요합니다.

<br>

1. 각 기기를 USB4 혹은 Thunderbolt로 연결합니다.
2. 대부분 자동으로 네트워크 어댑터가 인식됩니다. 자동 주소 할당이 원활하지 않은 경우가 빈번하므로, 서로 장치에 ping을 날려봅니다. (ICMP 허용 또는 개인 네트워크 설정)
3. 원활하지 않은 경우, 네트워크 설정에서 수동 IP 주소를 기입합니다.
4. ping 등 기능을 활용하기 위해서는 ICMP 등 기능의 활성화가 필요할 수 있습니다.
</details>

<br>

#### 유선 이더넷이 연결된 후

1. 기본 네트워크 순위를 조정해야 PC에서 기기의 데이터를 최대한 사용하지 않습니다.  
이에, 스크립트를 제공합니다. (Windows : `lantool.bat` macOS : `lantool.sh`)  
위 스크립트는 현재 네트워크 테이블을 조회한 뒤, 선택한 네트워크를 가장 후순위로 낮추거나, 복구합니다.

2. SlowMic의 네트워크 탭에서 사용하고자 하는 네트워크를 지정해야 합니다.

<br>

### 문제 해결

기본적인 해결책을 안내드립니다.

<br>

**1. 페이지가 열리지 않거나 스마트폰이 연결되지 않을 때**

- PC와 클라이언트는 **동일 네트워크**에 접속되어있어야 합니다. **개인 네트워크**(Windows)가 아닌, 공용 네트워크 등 설정에서는 연결이 차단될 수 있습니다.

- **방화벽/백신 소프트웨어**: 첫 실행 시, **macOS의 인증되지 않은 개발자**의 앱을 신뢰하거나, **Windows Defender 방화벽 경고**에서 SlowMic를 허용해야 합니다. (**개인 네트워크** 허용이 필요합니다.)  
또한, 일부 서드파티 보안 프로그램은 포트를 차단할  수 있습니다. 보안 소프트웨어에서 프로그램을 허용하거나, `8443`포트에 대한 접근을 허용하세요. 이외 포트를 직접 지정할 수도 있습니다.

- **VPN / 프록시 TUN 어댑터 자동 제외:** 기본적으로 fake-ip 모드의 프록시 TUN 어댑터(mihomo/Clash, sing-box, Surge 등 기본 `198.18.0.0/15` 대역)가 잡는 가상 주소를 건너뛰고 실제 LAN IP를 선택합니다. 특수한 네트워크 구성으로 IP 감지가 잘못된다면 설정의 바인딩 IP로 IP를 직접 지정해야 합니다.

<br>

**2. LAN 환경 및 USB 연결이 어려운 경우 : VPN 사용**

> [!WARNING]  
> PCM 오디오를 전송하므로, 예상보다 많은 네트워크를 사용할 수 있습니다.

- P2P VPN 연결이 방법이 될 수 있습니다. 직접 wireguard 연결을 구성하거나, tailscale 등 VPN 연결을 진행하고, ip 및 포트를 바인딩하여 사용할 수 있습니다.

- 이 경우, 트래픽은 인터넷에 노출될 수 있습니다. 적절한 보안 기능을 갖춘 VPN을 선택할 필요가 있습니다.

- 네트워크 환경에 따라 지연이 크게 증가할 수 있습니다.

<br>

**3. 웹소켓으로 연결되는 경우**

- `WebTransport` 연결이 되지 않는 경우, 자동으로 `WebSocket`을 통해 연결합니다. 이는 정상적인 동작입니다.

- **iOS 18**을 사용중인 경우, 설정 -> Safari 설정 -> WebTransport를 직접 허용해야 사용이 가능합니다.

<br>

**4. 네트워크 연결은 되었지만, 소리가 들어오지 않습니다**

- 클라이언트의 VU 미터가 움직이지 않는 경우, 마이크를 입력받지 못하고 있다는 의미입니다. 웹브라우저에 마이크 사용 권한이 부여되었는지, 웹사이트에서 마이크 사용을 허용했는지 확인해보세요.

- PC의 VU 미터가 움직이지 않는 경우, 마이크 신호를 전달받지 못하고 있다는 의미입니다. 비정상적인 동작입니다.

- SlowMic의 VU 미터는 움직이지만, 가상 오디오 장치의 VU 미터가 움직이지 않는 경우, SlowMic의 출력 탭을 확인하세요. 출력을 가상 오디오 장치로 설정해야 합니다.

- 가상 오디오 장치의 VU 미터가 움직이는 경우, 사용하고자 하는 프로그램에서 입력 장치 혹은 마이크 입력 장치를 가상 오디오 장치로 설정했는지 확인하세요.

<br>

**5. 소리가 끊기거나 지연이 너무 심합니다**

- Wi-Fi 네트워크의 혼잡이 이유일 수 있습니다.

- 5Ghz 혹은 6Ghz 대역폭을 사용하거나 유선 연결을 시도해야 합니다.

- **보정**을 사용하는 경우, 네트워크 연결 수준에 따라 기계음, 듣기 싫은 소리를 과장하여 출력할 수 있습니다. 안정적인 연결을 확보한 뒤, 사용해주세요.

<br>

**6. 핸드폰 켜놔야 하나요**

- 일단 아닙니다.  
백그라운드 상태에서도 동작을 유지할 수 있도록 설계되었으며, 전화, Siri 등 음성비서, 다른 앱이나 웹페이지가 마이크를 점유하면 SlowMic의 입력은 중단됩니다. 다른 앱이나 웹페이지가 점유를 중단하면 왠만해서는 SlowMic 페이지가 마이크 사용을 회복할겁니다.

- 다만, OS 별로 동작이 다를 수 있습니다.  
대부분의 모바일 장치는 마이크가 사용중일 경우, `🟠` 표시등을 띄웁니다. 이 표시가 계속 활성화 되는지 모니터링 하세요.  
입력이 중단된 경우, 웹 페이지가 활성화 되어도 마이크 입력이 재개되지 않는 경우에는 **직접 마이크를 활성화** 해야 합니다.

<br>

**6. 보정이 너무 느립니다**

- 어쩔 수 없어요. 이게 최선이에요.  
[bibe-code/GamingNoiseReduction](https://github.com/bibe-code/GamingNoiseReduction)에 많은 지원 부탁드립니다.

<br>

## 보정

Lite 릴리즈에는 보정 파이프라인이 포함되어있지 않습니다.

보정을 사용하지 않는 경우에는 스트리밍된 PCM 음성을 즉시 가상 오디오 장치에 출력합니다.  
이 경우, 가장 적은 지연으로 사용 가능하며, RTX-Voice, Discord (Krisp) 등에 직접 입력시킬 수 있습니다.

SlowMic, 혹은 다른 프로그램의 노이즈 억제기능을 사용하는 경우, 한쪽만 사용하는것이 좋습니다.  

> 모든 보정 파이프라인은 하이패스 필터 → sonora/aec3 → 소음 저감 → VAD → EQ를 거칩니다.  
> 하이패스 필터, sonora/aec3, VAD와 EQ는 켜고 끄기가 가능하지만, 음성이 잠깐 끊기게 됩니다.

### 1. RNNoise

[rnnoise](https://github.com/xiph/rnnoise)가 기본적으로 포함되어있습니다.  
비교적 저사양입니다. 돌발적인 소음(키보드, 마우스 클릭 등) 저감에 덜 효과적입니다.

### 2. DeepFilterNet

[DeepFilterNet](https://github.com/Rikorose/DeepFilterNet)가 기본적으로 포함되어있습니다.  
비교적 고사양입니다. 돌발적인 소음(키보드, 마우스 클릭 등) 저감에 더 효과적입니다.

### 3. SLOW

[SLOW](https://github.com/bIbE-code/GamingNoiseReduction)가 제공됩니다.  
비교적 고사양입니다. 돌발적인 소음(키보드, 마우스 클릭 등) 저감을 위해 제작되었습니다.

<br>

---

<br>

## 변경점

[Fix3dll/QuicMic](https://github.com/Fix3dll/QuicMic)의 다음 부분을 변경하였습니다.

1. Linux 지원 제거 : 리눅스에서는 Fix3dll/QuicMic를 사용하세요.

2. UI 환경 추가 : UI 환경을 추가했습니다. 창을 닫아도 연결은 계속됩니다.

3. CLI환경 및 실행 인자 제거 : CLI 환경과 실행 인자들을 제거하였습니다.

4. 설정 저장 추가 : 마이크 등 설정을 저장하는 기능을 추가하였습니다.

5. 한국어 지원 추가 : 한국어를 지원합니다.

6. 오디오 전처리 파이프라인 추가 : 오디오 전처리 파이프라인을 제공합니다. (Lite는 UI만을 제공합니다.)

7. 이외 자잘한 변경점

<br>

## 주절주절

<br>

**왜**

완전히 개인적인 필요에 의해 만들어졌습니다.  
게이밍 헤드셋 좋은 만큼 비쌉니다. 헤드폰이나 이어폰을 쓰는데 별도 마이크를 쓰는건 더 비싸고, 보기에도 흉합니다. 방송하는것도 아닌데.

처음에 맥북을 Garageband로 마이크 입력을 헤드폰 단자로 출력하고, 그걸 Windows PC의 라인 입력에 꽂아서 썼습니다. 선이 주렁주렁이고, 아이패드를 쓰려니 꼬다리가 필요하고. 충전도 못하고. 깔끔하지 못했습니다.  
그래서 네트워크로 음성 전송하는 프로그램들을 알아보니, 기능이 많거나 돈을 내야 했습니다. 앱 다운로드까지 필요했고요. 그래서 처음에는 네이티브 프로그램들을 빌드해보려 했는데, Fix3dll/QuicMic를 발견했습니다.

여기에 여러 기능들을 추가하면서 SlowMic가 되었습니다. 장점은 QuicMic의 요소이며, 추가한 기능은 취향에 따라 단점으로 느낄 수 있으니, 맞지 않는다면 QuicMic를 선택하세요.

<br>

**장점 1. 연결성**

(초기 릴리즈 후 벤치마크를 수행할 예정입니다)
usb 및 다른 연결 환경에서는 오히려 지연이 늘어날 수 있습니다. 와이파이가 너무 끊긴다. 할때 쓰세요.

<br>

**장점 2. 클라이언트 무설치**

클라이언트 장치는 웹브라우저 접속만으로 사용 가능합니다.  
호스트 장치도 가상 오디오만 설치하면 가정에서는 대부분 될거라 세팅이 어렵진 않을겁니다.  
솔직히 PC에 프로그램 까는건 그렇게 반감 없어도 모바일에 앱 설치는 거부감이 컸고, 배포하는 입장에서도 불편하게 개발자 모드니 뭐니. 앱스토어 올리면 또 수수료 문제 생기고, 광고 추가해야 하고.

<br>

**장점 3. 고성능**

QuicMic는 CPU 점유율 0% 수준을 지향했습니다. SlowMic는 UI 등을 추가함으로서 프로세스가 많아져 사양이 올라갔지만, CPU 1%, 메모리 6.5MB 수준의 점유율을 보였습니다. (Ryzen - 7800X3D)

<br>

단점 1. 보안 경고
브라우저 연결 시, 보안 경고가 표시됩니다. LAN 네트워크를 통해 접속하는 웹 페이지가 가지는 치명적인 약점으로, 신뢰를 추가할 수 있는 방법이 존재하지 않아, 브라우저가 보안 경고를 표시합니다.
다만, **변조된 앱** 등이 존재할 수 있으며, **공식 릴리즈만을 신뢰**해야합니다. **취약점 등 제보는 환영합니다.**

<br>

단점 2. 지연
**무선 네트워크를 사용하기에** 안정적이지 않은 네트워크 환경에서 지연이 크게 (수십~수백ms)로 발생하며, 지연을 제거하는 동작이 자주 발생하여 목소리의 찢어짐 등을 발생시킬 수 있습니다. 이 경우, 권장 네트워크 설정을 사용하거나, 대안을 사용할 수 있습니다.

<br>

**로드맵**

1. 노이즈 저감 솔루션 보강하기 - Not Yet

2. Microsoft Store, Appstore 또는 앱 서명 확보 - Not Yet

<br>

---

<br>

## 고급 사용자를 위해

### 직접 빌드하기

🚧 WIP

### 웹 UI 커스터마이징

QuicMic의 웹 UI 커스터마이징 기능을 유지했습니다.

웹 에셋(HTML/CSS/JS)는 바이너리에 내장되어 있지만, 재컴파일 없이, 실행 파일과 같은 폴더에 `web/` 디렉터리를 만들어 파일을 덮어쓸 수 있습니다.  
해당 파일이 있는 경우, 디스크의 파일을 제공하고, 없는 경우 기본 제공된 사본을 사용합니다.

```text

SlowMic.exe

web/

├── index.html

├── style.css

├── app.js

└── worklet.js

```


웹 에셋은 콘텐츠 기반 `ETag`와 `Cache-Control: no-cache`로 제공되므로 수정 후 브라우저를 새로고침하면 즉시 반영됩니다.

SlowMic는 Fix3dll/QuicMic에서 사용 가능한 웹페이지를 불러올 수 있습니다.

다양한 웹페이지들은 [custom_web](https://github.com/bIbE-code/SlowMic/custom_web) 폴더에서 확인할 수 있습니다.  
제작을 위한 가이드라인인 `custom_web/README.md`와 `custom_web/AGENTS.md`도 제공됩니다.

<br>

### 보안
- 페어링은 무작위의 6자리 핀을 생성하며, IP당 5회 실패 시, 30초간 입력 시도가 불가능합니다.
- 1대1 연결만이 가능합니다.
- TLS 인증서 (공인되지 않음)의 유효기간은 14일입니다.

<br>

### 업데이트 확인
- 업데이트를 자동으로 확인하지 않습니다.
- 수동으로 확인하면 버전이 있는지만 확인할 수 있습니다.

<br>

### 아키텍처 관련
- `AGENTS.md`를 참조하세요

<br>

---

## Credits

- This repository is forked from [Fix3dll/QuicMic](https://github.com/Fix3dll/QuicMic). The audio streaming architecture are fully powered by QuicMic, with a GUI wrapper and a real-time audio preprocessing pipeline added for personal use.

- This repository uses [tauri-apps/tauri](https://github.com/tauri-apps/tauri) for UI.

- This repository uses [dignifiedquire/sonora](https://github.com/dignifiedquire/sonora) for audio noise suppression pipeline.

- SLOW 관련 사항은 [bIbE-code/GamingNoiseReduction](https://github.com/GamingNoiseReduction)을 참조하세요.

- This repository uses [xipi/rnnoise](https://github.com/xiph/rnnoise) for noise suppression.

- This repository uses [rikorose/deepfilternet](https://github.com/rikorose/deepfilternet) for noise suppression.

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
<br>

- The full text of all third-party crate licenses is available in `THIRD-PARTY-LICENSES.html`, attached to each GitHub Release.

<br>

## Licences
 
**GNU General Public License v3.0 or later** 라이선스를 따릅니다.  
자세한 내용은 [`LICENSE.md`](LICENSE.md)를 참고하세요.
