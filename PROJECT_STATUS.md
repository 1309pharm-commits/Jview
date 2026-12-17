# PROJECT_STATUS — 장씨인력사무소 × DejaView

## 2026-12-17 · Windows 주도주 7종과 ETF 가격 변환

- 차트의 과녁 아이콘으로 인력사무소를 연다. GTS 네 상품은 유지한다. 그 아래에서 목표가나 존 하단·상단을 입력하면 QQQ와 TQQQ, SOXX와 SOXL의 가격을 양방향으로 환산한다. 기존 3분할 계산기는 제거했다.
- 미국 주식 143종의 비교 순위를 계산한 후 거래 가능한 상위 28개 계약 안에서 최대 7개를 표시한다. 거래대금, 선물 이력, 지지 존을 통과해야 한다. 부족하면 비워 둔다. 신호나 매매 권한을 추가하지 않았다.
- Windows판은 시작 시 15초 대기를 없앴다. 이전과 같은 4시간 기준 시각의 유효한 결과만 재사용하고, 미국 거래일이 같으면 현물 순위를 재사용한다. 수집 중에는 4개씩 확인해 통과한 후보를 먼저 표시한다.
- 공개 자료를 사용한 서버 측 시험에서 신규 수집 약 63초, 당일 현물 순위 재사용 약 20초가 걸렸다. PC와 네트워크에 따라 달라진다. Windows 실기기, 운영 서버 연결, 모바일 변경은 이번 범위에서 확인하지 않았다.

## 2026-12-17 · Windows WX-2 수정판

- `feat/office-pilot`에서 이전 통합판의 중복 버튼을 제거했다. 차트 오른쪽 위 과녁 아이콘이나 탭 우클릭으로 장씨인력사무소를 연다. 현장기상대는 GTS 네 종목 위에 있다.
- 트레이 Quit로 이전 버전을 종료한다. ZIP 전체를 새 폴더에 풀고 `runtime`을 그대로 둔 상태로 `DejaView.exe`만 실행한다. 시작할 때마다 캐시에 실행 파일을 풀던 경로를 없앴다. 기존 데이터 경로는 유지한다. 오류가 나면 실패한 단계와 가능한 경우 Windows 번호가 표시된다.
- 이 PC의 이번 주 WX-2 발행본을 먼저 읽는다. 없으면 현재 공개 자료로 다시 계산한다. 둘은 수정된 과거 자료 등으로 차이가 날 수 있다. 운영 발행과 알림은 건드리지 않는다. GTS, 주도주, 기상대는 별도로 자료를 갱신한다.
- 자료 재생과 수집 실패 분리, 파일 누락과 무결성 오류를 시험했다. 사용자 PC의 오류 번호는 이전 버전이 남기지 않아 확인할 수 없었다. Windows 실기기 동작은 미확인이다.

## 2026-12-17 · Windows 통합판 이력

- 기준은 `feat/office-pilot`의 Jview `384b54bfb86e5938ff45f5490459bfa61bb40206`와 trading-core `a7657eedd00c387da6d5d9d2463b0fb9eeafb788`이다. 새 버전은 각 저장소에서 `git log -1 -- PROJECT_STATUS.md`로 확인한다.
- 기존 앱을 트레이에서 완전히 종료하고 Windows 통합판 `DejaView.exe`를 실행한다. 기존 앱 데이터 경로를 그대로 쓴다. 이전 실험용 프로필의 데이터는 자동으로 복사하지 않는다. 상단 인력사무소 또는 탭 우클릭 메뉴에서 연다.
- Windows 통합판은 공개 시세로 BTC·ETH·QQQ·EWY의 GTS v1·v2를 직접 계산한다. 저장된 운영 연결이 있으면 이를 우선한다. 서버 원문 동기화와 휴대폰 연결은 기존 Access 인증 경로를 사용한다. Windows 통합판을 만들 때만 읽기 전용 계산 패키지를 빌드에 포함한다. 패키지를 넣지 않은 일반 소스 빌드는 서버 연결 전용이다.
- 네 상품의 기록 자료를 계산기에 넣고 앱 모델의 차트 표시까지 확인했다. 테스트 네트워크에서는 거래소가 1초 안에 응답하지 않아 실시간 존이 보류됐다. 실제 Windows 화면, 개인 저장 데이터 복원 및 운영 서버는 미확인이다. 운영 설정과 업로더, 알림, 주문은 변경하지 않았다.
- 아래의 별도 프로필과 주도주 전용 모드는 이전 실험판의 이력이다.

---

## 2026-12-17 · 첫 실사용판

두 저장소에서 `feat/office-pilot`을 함께 사용한다. 이 문서가 포함된 커밋은 각 브랜치의 `git log -1 -- PROJECT_STATUS.md`로 확인한다.

- Jview 기준 `d1b4362969904eb4f5203887c3e3ea884250469b`. trading-core 기준 `7b6e95a63709ca2a928f7555ab9b3202207e3cdc`와 `e536877fce4bcec106c1cabcd70ee6ec6c89557d`의 통합본 `ba683848457b06bd7bc1cb794910a1156504bee5`.
- 순위는 미국 정규장 마감 자료, 선물 지지 구간은 4시간 확정봉을 사용한다. 기존 네 상품과 별도로 선택 필드 officePilot을 읽는다. PC 단독 실행은 클라우드 인증 없이 공개 시세만 사용하며 기존 운영 자료는 포함하지 않는다.
- Android는 사무소 토큰만 시스템 키로 암호화한다. 저장 실패 시 일반 설정으로 대체하지 않는다. 2단계의 Android 차단 설명은 이전 버전에 해당한다.
- 12월 16일 미국장 기준 로컬 자료 생성, Java 저장 코드 컴파일과 별도 JNI 타입 확인을 수행했다. Android 기기 및 운영 연결은 미확인이다. 기본 브랜치, 배포, 운영 설정, 예약 작업, 주문과 알림은 변경하지 않았다.

---


같은 내용을 두 저장소에 둔다: Jview `PROJECT_STATUS.md`, trading-core `PROJECT_STATUS.md`.
**작업할 때마다 두 파일을 함께 갱신한다**(완료·미완료·시험 결과·SHA·운영 반영 여부).

갱신: 2026-12-17 (2단계 최종 마무리)

## 1. 기준 브랜치

| 저장소 | 브랜치 | 직전 공식 기준 | 이번 커밋 |
| --- | --- | --- | --- |
| Jview (DejaView, GPL fork) | `feat/office-tab-zones` | `b7f4e4c2ea6663e7c64f1f81b985245f3c73b45b` | 이 문서를 담은 커밋(`git log -1`) |
| trading-core (장씨인력사무소) | `feat/office-dejaview-feed` | `dbe951a50de503097d9f56ca1477cd4a2a8c81cd` | 이 문서를 담은 커밋(`git log -1`) |

- 두 브랜치 모두 feature 브랜치다. **main 병합 안 함.**
- 운영 checkout `C:\Projects\zone-nexus-v2`(예약 작업이 사용)는 건드리지 않았다.

## 2. 운영 반영 여부

| 항목 | 상태 |
| --- | --- |
| Cloudflare Worker 코드 배포 | **안 함** (이 단계는 Worker 변경 없음) |
| Cloudflare Access 정책·서비스 토큰 발급 | **안 함** (사용자 작업, 승인 대기) |
| Worker 비밀값(`ACCESS_*`) | **변경 안 함.** 값은 읽을 수 없으므로 덮어쓰지 않고 실제 인증 시험으로 판정 |
| DejaView 운영 연결 | **안 함** (토큰 없음) |
| 업로더·엔진·텔레그램·자동매매 | **변경 없음** |
| DejaView 배포(릴리스 태그·업데이트) | **안 함**. 로컬 릴리스 빌드만 있음 |

## 3. 완료 항목

### 2단계 (Windows)
- 인력사무소 탭(PC 탭, 휴대폰 하단 메뉴), 연결 양식, v1/v2 표시 토글
- `/api/dashboard` 읽기 전용 조회(30초, 백그라운드), Cloudflare Access 서비스 토큰 헤더
- GTS v1·v2 존을 Binance 선물 4종(`BTCUSDT.P`, `ETHUSDT.P`, `QQQUSDT.P`, `EWYUSDT.P`)에만 그림. 공통 존(굵은 테두리)·겹침 표시
- 보안: HTTPS만, 리다이렉트 안 따라감(3xx = 거부), 다른 출처로 헤더 안 넘김, 주소는 URI 파서로 출처까지만, 비밀값은 입력한 주소·client id에만 결합, Windows 자격 증명 관리자 보관, 로그·오류에 비밀값 없음
- 신선도: `builtAt` 90초 초과 또는 60초 넘게 미래면 숨김, STALE 문서는 존 없음, 인증 거부 시 즉시 제거, 연결 변경 시 이전 존 즉시 제거
- 저장·삭제 실패 시 실제로 바뀐 경우에만 다시 시작, 바뀐 연결로 늦게 온 응답은 버림
- **(이번) 상품 검증 강화**: BTC·ETH = `PERPETUAL`, QQQ·EWY = `TRADIFI_PERPETUAL`. QQQ·EWY v2는 `BINANCE_FUTURES` + `{SYM}USDT` + `gtsMode=LIMITED` + `mode=gts-limited` + `marketData.contractType=TRADIFI_PERPETUAL`이 모두 있어야 표시. 필드 누락 = 형식 오류, 다른 값 = 다른 상품
- **(이번) 리플레이 중에는 재생 위치와 상관없이 실시간 존을 항상 숨김**, 리플레이 종료 시 복구
- **(이번) heartbeat 정상 + `builtAt` 90초 초과**: 존을 숨기는 보수적 정책으로 확정, 문서화(`docs/DEJAVIEW_FEED.md` "heartbeat" 절)
- **(이번) Windows 종료 지연 조사**: 지연 아님. 알림을 계속 돌리려고 창을 닫으면 트레이로 숨는 기존 기능(`keep_in_tray`, 기본 켬, fork main `1109d8c5`, 사무소 작업 이전)이다. 트레이 유지를 끄면 0.36~0.40초에 종료되고, 사무소 요청이 걸려 있어도 같다. 사무소 기능이 없는 기존 빌드도 0.37~0.40초
- trading-core 문서 `docs/DEJAVIEW_FEED.md`: 인증 조건, 서비스 토큰으로 읽을 수 있는 GET 17개, 안드로이드 차단, 상품 규칙, heartbeat 정책, 리플레이 정책

### Android
- **운영 토큰 사용 차단**: 저장을 거부하고 요청에도 싣지 않음(`TOKEN_ALLOWED = !cfg!(target_os = "android")`). 탭은 보이고 "Not connected"

## 4. 미완료 항목

| 항목 | 단계 | 비고 |
| --- | --- | --- |
| 서비스 토큰 발급·Access 정책 추가 | 사용자 | 승인 후 사용자가 직접 |
| 운영 연결 시험(OTP·업로더 영향, 존 가격 일치, STALE, 30분 폴링 등) | 운영 시험 | 계획: `C:\Projects\wt\reports\office-phase2\PROD-TEST-PLAN.md`(로컬, 외부 게시 안 함) |
| `ACCESS_REQUIRED`·팀 도메인·AUD 일치 직접 확인 | 운영 시험 | 값 조회 불가. 실제 인증 결과로 판정 |
| Android Keystore 연동, APK 빌드·실기기 시험 | **2-B** | 그전까지 Android 토큰 차단 유지. 이 PC에 Android SDK 없음 |
| 가격 알림 실제 발송 시험 | 운영 시험 | 생성·표시만 확인 |
| 이미 있던 Jview 단위 시험 실패 5건 | 별도 | changelog×2, cjk, portable_binary, broker 정적 검사. 사무소와 무관, 변경 전부터 실패 |
| main 병합, DejaView 릴리스 | 별도 승인 | |
| 범위 밖 | — | GTS 엔진, 주도주 선정, 매크로 분석, 자동매매(GPT 별도 연구) |

## 5. 시험 결과 (2026-12-17)

| 시험 | 결과 |
| --- | --- |
| Jview `cargo test --lib`(전체) | 10879 통과, 5 실패(기존 실패: changelog×2, cjk, portable_binary, broker — 사무소와 무관), 204 생략 |
| Jview 사무소 관련(`office`, `i18n`, `layout_tests`, `service::net`, `sync::record::policy`) | 303 통과, 0 실패, 1 생략(공용 DNS 필요) |
| Jview `cargo fmt --check`, clippy | fmt 통과. clippy 라이브러리 경고 0. `--all-targets`는 경고 3건이 있으나 모두 이번에 건드리지 않은 업데이트 코드(`src/service/update/`)의 기존 경고 |
| Jview Windows 빌드 | 릴리스 성공(6분 24초), 디버그 성공. 시험용 데이터 주입 문자열: 릴리스 0건, 디버그 1건 |
| trading-core 회귀(`node --test tests/office/*.test.mjs tests/v2/*.test.mjs tests/ui/zone-office.test.mjs tests/ops/*.test.mjs tests/v2/weather/*.test.mjs`) | 683건 중 683 통과, 0 실패 |
| 상품 검증 시험이 결함을 잡는지(변이 시험) | 새 검사를 끄면 새 시험 3건이 실패. 원래 코드로 되돌림 |
| 앱 실행: 리플레이 | 디버그 빌드 + 시험 데이터: 리플레이 첫 봉·마지막 봉(2577/2577) 모두 존 숨김과 안내 표시, "Live"로 끝내면 존 복구 |
| 앱 실행: 연결 양식 | 릴리스 빌드: 잘못된 주소 오류, Secret 재입력 오류, 자격 증명 관리자 저장·재시작 복구·Forget 삭제 |
| 앱 실행: 종료 시간 | 위 3절 참고 |
| Android 빌드 | **안 함**(SDK 없음, 2-B) |

## 6. 다음 작업 하나

사용자가 서비스 토큰을 발급하고 정책에 추가한 뒤, Windows 릴리스 빌드로 운영 연결 시험 계획을 실행한다.
