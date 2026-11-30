# logistics-sales

일본에서 수입해 한국에서 판매할 제품을 입력하면, 관련 법령·고시·관세율을 찾아 **법적·세무·물류 체크리스트**를 만들어 주는 내 컴퓨터 전용 프로그램입니다.

- 법령·행정규칙·해설 자료·관세율을 내려받아 내 컴퓨터의 `data.db`에 저장합니다.
- 제품 유형과 HS 코드 후보는 내 컴퓨터에서 돌아가는 AI(Ollama)가 고르고, 체크리스트 작성과 근거 확인은 Claude가 합니다.
- 모든 항목에는 근거 조문과 원문 인용이 붙고, 근거가 약한 항목은 "확인 필요" 또는 "누락 가능"으로 표시됩니다.

> **주의:** 이 결과는 확인을 돕는 자료일 뿐입니다. **최종 판단은 반드시 관세사·세무사에게 확인하세요.**

## 1. 미리 설치할 것

1. **Python 3.13** — https://www.python.org 에서 설치 (설치 화면에서 "Add python.exe to PATH" 체크)
2. **Rust** — https://rustup.rs 에서 `rustup-init.exe`를 받아 기본값으로 설치
3. **Ollama** — https://ollama.com 에서 설치한 뒤, PowerShell에서 모델을 받습니다.

   ```powershell
   ollama pull qwen3:4b-instruct-2507-q4_K_M
   ```

## 2. 키 발급

| 키 | 받는 곳 | 설정 파일 항목 |
|---|---|---|
| 국가법령정보센터 Open API **OC** 값 | https://open.law.go.kr → 회원가입 후 Open API 사용 신청 (OC는 보통 가입한 이메일의 @ 앞부분) | `law_oc` |
| 관세청 **UNI-PASS 인증키** (관세율 조회) | https://unipass.customs.go.kr → 오픈API → 사용 신청 | `unipass_key` |
| **Anthropic API 키** | https://console.anthropic.com → API Keys | `anthropic_api_key` |

## 3. 설정 파일 만들기

저장소 맨 위 폴더(이 README가 있는 곳)에서 PowerShell을 열고:

```powershell
copy config.example.toml config.toml
notepad config.toml
```

`law_oc`, `unipass_key`, `anthropic_api_key`에 위에서 받은 값을 넣고 저장합니다. `config.toml`에는 키가 들어 있으니 다른 사람과 공유하지 마세요.

## 4. 자료 내려받기

저장소 맨 위 폴더에서:

```powershell
pip install -r ingest/requirements.txt
python -m ingest refresh
```

자료마다 `ok:개수` 또는 `error:이유`가 출력됩니다. 법령이 바뀌었을 때 같은 명령을 다시 실행하면 최신 내용으로 갱신됩니다.

## 5. 프로그램 실행

```powershell
cd app
cargo run -- serve
```

`http://127.0.0.1:8787` 이 출력되면 브라우저에서 http://127.0.0.1:8787 을 엽니다. "새 제품"에서 제품 정보를 입력하면 체크리스트가 만들어집니다. 끝낼 때는 PowerShell 창에서 `Ctrl+C`를 누릅니다.

예시 제품 6개로 결과를 점검하려면(`app` 폴더에서):

```powershell
cargo run -- eval
```

## 문제 해결

- **빌드 중 `LNK1104` 오류** — 폴더 경로가 너무 길어서 생깁니다. 빌드 결과물을 짧은 경로에 두도록 설정한 뒤 다시 실행하세요.

  ```powershell
  $env:CARGO_TARGET_DIR = "C:\rt"
  cargo run -- serve
  ```

- **"로컬 LLM(Ollama)에 연결할 수 없습니다"** — Ollama 프로그램이 실행 중인지 확인하세요.
- **`data.db`에 `VACUUM`을 실행하지 마세요.** 검색 색인이 망가질 수 있습니다. 문제가 생기면 `data.db`를 지우고 `python -m ingest refresh`를 다시 실행하면 됩니다 (단, 등록한 제품 목록도 함께 지워집니다).
