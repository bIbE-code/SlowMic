# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-05

`Fix3dll/QuicMic` v0.2.5 포크 기반 `SlowMic Lite` 최초 릴리즈.

### Added
- 데스크톱 GUI 및 시스템 트레이/메뉴바 통합 (Windows, macOS)
- `SlowMic Lite` / `SlowMic` 에디션 분기 구조(`slow` feature 플래그, `BuildInfo`)
- YAML 설정(`config.yaml`) 및 Windows 포터블 `user/` 디렉터리 모드
- 한국어(`ko`/`en`) 리소스 추가
- 오디오 출력 장치 무중단 구현
- macOS(`.dmg`) 및 Windows(단독 `.exe`, 포터블 `.zip`) 4타겟 릴리즈

### Changed
- 프로젝트를 `QuicMic`에서 `SlowMic` / `SlowMic Lite`로 변경
- 초기 오디오 출력 장치 미감지 시 오류 종료 대신 대기 모드로 서버 정상 실행

### Removed
- 터미널 CLI(`src/main.rs`, `src/app/mod.rs`), `clap`, `qr2term`, `window-vibrancy` 의존성
- Linux 지원, `cargo-dist` / crates.io 배포 파이프라인 및 `cliff.toml`

---

<!-- Upstream Fix3dll/QuicMic history -->

## [0.2.5] - 2026-11-19

### Upgrade notes

- **Customized `web/` folder:** `index.html`, `app.js`, `style.css` and `worklet.js` changed together in this release. If you override any of them with a local `web/` folder next to the executable, update all of them (or remove the folder); mixing old and new files can make the gain extremely quiet.
- **Gain** is now shown as perceived loudness (25–300%). Your saved setting carries over (1.0x → 100%, 3.0x → 195%).

### Security

- Dependency update fixes RustSec advisories in the QUIC stack used by WebTransport (quinn-proto, quinn-udp). Upgrading is recommended.

### Changed
- Convert architecture diagram to Mermaid by @Fix3dll
- Render annotated tag messages as release notes by @Fix3dll
- Replace latency-recovery Off with a 50-500 ms range by @Fix3dll
- Perceived-loudness gain slider with clip warning by @Fix3dll
- Include arm64 Windows and Linux targets by @Fix3dll
- Enforce LF line endings via .gitattributes by @Fix3dll
- Bump dependencies in Cargo.lock by @Fix3dll
- Bump rustls from 0.23.45 to 0.23.46 by @dependabot[bot] in [#4](https://github.com/Fix3dll/QuicMic/pull/4)

### Fixed
- Size ring buffer for the max source sample rate by @Fix3dll
- Log client address instead of token on rejected sessions by @Fix3dll
- Fix clone directory case in README by @Bill-LTL in [#5](https://github.com/Fix3dll/QuicMic/pull/5)

### New Contributors
* @Bill-LTL made their first contribution in [#5](https://github.com/Fix3dll/QuicMic/pull/5)
* @dependabot[bot] made their first contribution in [#4](https://github.com/Fix3dll/QuicMic/pull/4)

## [0.2.4] - 2026-09-19

### Added
- Add Linux setup with autostart and separate troubleshooting items by @Fix3dll

### Changed
- Release v0.2.4 by @Fix3dll
- Bump dependencies in Cargo.lock by @Fix3dll
- Polish lan detection and add vbox adapter filter by @Fix3dll
- Merge pull request #2 from hu3rror/fix/safari-wt by @hu3rror in [#2](https://github.com/Fix3dll/QuicMic/pull/2)

### Fixed
- Filter proxy-TUN fake-ip from LAN IP detection by @hu3rror in [#3](https://github.com/Fix3dll/QuicMic/pull/3)
- Satisfy clippy chunks_exact_to_as_chunks with as_chunks by @Fix3dll

### New Contributors
* @hu3rror made their first contribution in [#3](https://github.com/Fix3dll/QuicMic/pull/3)

## [0.2.3] - 2026-07-12

### Changed
- V0.2.3 by @Fix3dll
- Publish to crates.io via Trusted Publishing by @Fix3dll

### Fixed
- Recover from microphone interruptions by @Fix3dll

## [0.2.2] - 2026-06-28

### Changed
- V0.2.2 by @Fix3dll
- Prepare crate for crates.io publishing by @Fix3dll
- Skip docs-only changes via paths-ignore and cancel superseded runs by @Fix3dll

## [0.2.1] - 2026-06-27

### Changed
- V0.2.1 changelog by @Fix3dll

### Fixed
- Reliable WebSocket fallback + surface it to the user by @Fix3dll

## [0.2.0] - 2026-06-27

### Changed
- Trigger releases on tag push instead of manual dispatch by @Fix3dll
- Migrate releases to cargo-dist with native x86_64 + arm64 builds by @Fix3dll
- Initial commit by @Fix3dll

### New Contributors
* @Fix3dll made their first contribution

[0.2.5]: https://github.com/Fix3dll/QuicMic/compare/v0.2.4...v0.2.5
[0.2.4]: https://github.com/Fix3dll/QuicMic/compare/v0.2.3...v0.2.4
[0.2.3]: https://github.com/Fix3dll/QuicMic/compare/v0.2.2...v0.2.3
[0.2.2]: https://github.com/Fix3dll/QuicMic/compare/v0.2.1...v0.2.2
[0.2.1]: https://github.com/Fix3dll/QuicMic/compare/v0.2.0...v0.2.1
