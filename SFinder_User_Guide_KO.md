# sfinder-wasm 사용자 가이드

이 문서는 현재 `sfinder-wasm` 엔진의 기능과 입출력 규칙을 사용자 관점에서 설명합니다.

## 1. 기능 선택 가이드

| 원하는 작업 | 기능 (`kind`) |
|---|---|
| 패턴에서 가능한 모든 PC 해법을 커버리지 순 Fumen으로 출력 | `path` |
| 패턴 전체의 PC 성공률과 실패 큐 확인 | `chance` |
| PC하면서 특정 Save 조건을 만족하는 비율 계산 | `saves` |
| 성공 큐를 모두 커버하는 최소 해법 세트 찾기 | `minimals` |
| 저장 미노(T/I/L/J/O/S/Z)별 최소 해법 세트 찾기 | `per-save-minimals` |
| 정확한 큐 1개의 추천 PC 해법 1개 | `solve-one` |
| 정확한 큐 1개의 모든 PC 해법 | `solve-all` |
| P+1 길이 큐 1개의 Save별 모든 PC 해법 | `per-save-all` |
| 지정 Fumen 배치의 큐 커버율 계산 | `cover` |
| 지정 Fumen 배치의 커버율 + PC 성공률 동시 비교 | `cover-percent` |
| 같은 채움 영역을 만드는 대체 배치 탐색 | `congruent` |
| 대체 배치 탐색 + 큐 커버율 계산 | `congruent-cover` |

## 2. 공통 입력 규칙

PC와 Batch 모두 `client.request(kind, input, { onProgress, signal })`로 진행 단계를 받을 수 있습니다. `onProgress({ phase, detail })`은 실제로 실행한 단계만 알립니다. 예를 들어 `ready`에는 준비된 높이 `detail.clear`가 들어갑니다. 요청 오류에는 `name`·`message`와 선택적인 `code`·`details`가 있고, 실행 중 취소하면 워커를 종료합니다. 직접 워커 메시지를 읽거나 WASM을 호출하는 경우 [v2 응답 형식과 저수준 함수](docs/API_REFERENCE.md#worker-protocol-v2)를 참고하세요.

- 워커의 `input`에는 [기능별 허용 키](docs/API_REFERENCE.md#allowed-worker-input-keys)만 넣어 주세요. 목록에 없는 키는 값이 `undefined`여도 `RangeError`가 납니다. `signal`과 `onProgress`는 세 번째 인자에 넣습니다.
- 워커와 직접 호출 모두 `useHold`, `blueGarbage`, `mirror`에는 `true` 또는 `false`를 사용하세요. `"false"` 같은 문자열, 숫자, `null`은 `RangeError`가 납니다.

### Fumen과 높이 (`clear`)
- PC 분석은 첫 Fumen 페이지의 필드에 잠긴 피스까지 포함합니다. `clear`는 **2~6줄**, 기본값은 `4`입니다. 단일 큐 명령과 `per-save-minimals`는 결과에도 `clear`를 반환합니다.
- PC 회전과 킥은 `sfinder-man` 래퍼와 같은 **Jstris 180** 규칙을 따릅니다. 원본 SFinder의 기본 설정은 90도 회전만 허용하는 SRS입니다.
- 선택한 높이 위에 블록이 있으면 입력 오류입니다.
- `path`, `chance`, `saves`, `minimals`에서는 빈칸 수가 양의 4의 배수여야 합니다. 빈칸 4개당 최소 한 피스가 필요합니다. 예를 들어 24칸이 비었다면 각 큐가 6피스 이상이어야 합니다. 꽉 찬 보드, 맞지 않는 빈칸 수, 짧은 패턴은 `RangeError`가 납니다. 정상 입력에 해가 없으면 `minimals`를 제외하고 0개 또는 0%를 반환합니다.
- `cover`, `cover-percent`, `congruent`, `congruent-cover`는 다중 페이지 Fumen을 지원합니다.

### 큐 패턴 (`pattern`)
```text
TOILJSZ                      고정 큐
*p7                          7미노 전체 순열
[JSZO]!                      목록 미노 전체 순열
[LJISZ]p4                    목록에서 4개 순열 선택
[^TIL]!                      제외 표현
I[JS]![TO]!,*p2              쉼표로 구간 연결
TI,[JOS]!,*p2;TO,[IJS]!,*p2  브랜치별 결과 합산 (중복 포함)
```
- 줄바꿈(LF, CR, CRLF)은 `;`와 같습니다. `TI`와 `OT`를 두 줄에 적으면 `TIOT`가 아니라 `TI;OT`입니다. 빈 브랜치는 무시하며 나머지 브랜치의 큐 길이는 같아야 합니다.
- 브랜치마다 같은 큐가 나와도 각각 셉니다. 원본 SFinder `percent`는 큐를 필요한 길이로 자른 뒤 중복을 제거하므로 분모와 성공률이 달라질 수 있습니다.
- 잘못된 패턴은 보정하지 않고 오류를 발생시킵니다.
- 단일 큐 명령(`solve-one`, `solve-all`, `per-save-all`)은 패턴이 아니라 정확한 큐 문자열만 받습니다.

### Hold (`useHold`)
`useHold: true`(기본값)이면 일반 1슬롯 Hold를 허용합니다.

## 3. Path (`path`)

입력 패턴에서 하나 이상의 케이스가 도달할 수 있는 **모든 서로 다른 PC 해법**을 구해 Fumen으로 출력합니다.

- 페이지 순서는 **커버리지 내림차순**, 동률 시 정규 해법 키 오름차순입니다.
- 미노 종류별로 차지한 칸이 같으면 한 해법으로 셉니다. 원본 SFinder는 같은 그림도 배치 이력에 따라 따로 셀 수 있어 전체 해법 수가 조금 다를 수 있습니다.
- 각 페이지 주석은 `32.86% (1656/5040)` 형식이며 분모는 전체 케이스 수입니다.
- 모든 케이스에서 PC가 불가능하면 `fumen`은 `null`입니다.

## 4. Chance (`chance`)

각 케이스에서 PC 가능 여부만 판정해 `total`, `success`, `failed`, `failedQueues`, `percent`를 반환합니다. `outputMode: 'count'`를 지정하면 실패 큐 목록을 생략하고 큰 패턴도 접두사 가중치로 빠르게 합계만 계산합니다. 유효한 패턴이 0개 큐로 전개되면 모든 카운트와 퍼센트는 `0`입니다.

## 5. Saves (`saves`)

각 큐에서 가능한 **모든 정확한 Save 결과**를 먼저 모은 뒤, 그 결과 집합 전체에 대해 조건식을 평가합니다. 같은 미노의 중복도 보존합니다.

```text
T          T를 포함하는 Save 결과가 하나 이상 존재
TI         한 Save 결과 안에 T와 I가 동시에 포함
T||I       T 또는 I를 Save 가능
T&&I       T Save와 I Save가 각각 가능 (서로 다른 해법이어도 됨)
^T         T가 없는 Save 결과가 하나 이상 존재
!T         T가 들어가는 Save 결과가 아예 없음
TT         T가 2개 들어가는 Save 결과가 존재
/TT/       정확한 Save 문자열에 정규식 적용
(T||I)&&!O 괄호로 우선순위 지정
```

- `saves`에서는 `TI`와 `T&&I`, `^T`와 `!T`가 서로 다른 의미입니다.
- 마지막 bag의 잔여 미노를 계산해야 하므로 모든 브랜치가 마지막 bag 정보를 가져야 합니다.
- `wantedSave`를 생략하거나 `""` 또는 `"ALL"`로 주면 모든 Save 결과별 통계를 `saveResults`로 반환합니다.
- 여러 조건을 쉼표 문자열(`"^T,!T,T#T/I,I"`)이나 배열(`["^T", "!T", "T#T/I", "I"]`)로 주면 열거를 한 번만 공유해 `wantedSaveResults`에 순서대로 반환합니다.
- `expression#alias`로 표시용 별칭을 붙일 수 있으며, `#` 뒤부터 다음 쉼표까지는 표시 문자열로 취급하므로 별칭 안에 `/`를 넣어도 안전합니다.

## 6. Minimals (`minimals`)

기본적으로 성공 케이스를 모두 커버하는 **최소 해법 수 `minimalCount`(K)의 해법 세트**를 찾습니다.

해가 없으면 `no minimal:`로 시작하는 `Error`가 납니다. `no PC solutions found`는 입력 보드와 패턴에 해가 없다는 뜻이고, `no PC solutions matched wantedSave`는 해가 있지만 Save 조건을 만족하는 해가 없다는 뜻입니다.

```js
{
  sourceFumen,
  pattern: '*p7',
  clear: 4,
  wantedSave: 'ALL',
  useHold: true,
  sizeSolver: 'auto',
  quality: 'bounded',
}
```

### Save 필터 동작
- `wantedSave` 생략, `""`, `"ALL"`은 필터 없음입니다(이 경우 마지막 bag이 없는 고정 큐도 허용).
- `saves`와 달리 **해법 하나하나의 정확한 Save 멀티셋**을 개별 판정하므로, 단일 해법 기준에서는 `^X == !X`, `XY == X&&Y`가 됩니다. 중복(`T`, `TT`, `/TT/`)은 그대로 구분합니다.

### 최소 해법 수와 배치 품질

`sizeSolver`는 최소 해법 수 K를 증명할 방법을 정합니다. 기본값 `'auto'`는 문제를 축소한 뒤 Rust로 먼저 풉니다. 예상 탐색량이 크거나 8,000개 노드를 방문해도 증명이 끝나지 않으면 CP-SAT가 같은 행렬에서 K를 증명합니다. CP-SAT를 지원하지 않는 환경에서는 대신 HiGHS를 씁니다.

`'rust'`, `'highs'`, `'cpsat'`으로 직접 지정할 수도 있습니다. `'rust'`를 지정하면 다른 솔버로 넘기지 않고 증명이 끝날 때까지 탐색하므로 오래 걸릴 수 있습니다.

해법이 많은 5~6줄 보드에서는 `minimals`와 `per-save-minimals`가 K를 증명하는 데 수 분 이상 걸릴 수 있습니다. 워커 요청의 `signal`에 `AbortSignal`을 넘기면 도중에 취소할 수 있습니다.

| `quality` | 같은 K에서 해법을 고르는 방법 |
|---|---|
| `'bounded'` (기본값) | 제한 탐색: 정해진 예산 안에서 품질 최적 증명을 시도하고, 필요하면 2↔2 개선을 수행합니다. |
| `'optimal'` | 최적 증명: 배치 품질이 가장 좋은 조합임을 증명합니다. |
| `'refine'` | 로컬 개선: 제한 탐색을 거치지 않고 2↔2 개선을 수행합니다. |

**배치 품질**은 해법을 얼마나 쉽게 둘 수 있는지를 4(가장 쉬움)부터 1(가장 어려움)까지로 나타냅니다. 그 큐로 둘 수 있는 순서 중 가장 쉬운 순서의 난이도로 정하며, 난이도는 다음 두 값의 합입니다.

- 미노를 하나 놓을 때마다 같은 열 위쪽에 블록이 있는 빈칸의 수. 줄이 지워졌다면 지운 뒤의 보드에서 셉니다. 처음 보드에서 이미 덮여 있던 칸은 세지 않고, 마지막 미노를 놓은 뒤에도 세지 않습니다.
- 이미 지워진 줄을 사이에 두고 위아래로 나뉜 미노의 수.

| 난이도 | 배치 품질 |
|---|---|
| 0~2 | 4 |
| 3~5 | 3 |
| 6~9 | 2 |
| 10 이상 | 1 |

소프트드롭, 밀어 넣기, 회전 넣기가 필요해도 난이도는 오르지 않습니다. `minimals`는 큐마다 선택된 해법 중 품질이 가장 좋은 것을 기준으로 삼고, 품질이 가장 낮은 큐부터 비교해 해법 조합을 고릅니다.

K가 빨리 증명돼도 필수 해법 외에 수백 개의 후보 중 수십 개를 더 골라야 하는 보드에서는 `'optimal'`이 15분 안에 끝나지 않을 수 있습니다. 품질 탐색 시간을 줄이려면 `'bounded'`나 `'refine'`을 사용하세요.

최적 증명에서 `qualitySolver`로 품질 솔버를 지정할 수 있습니다. 예를 들어 `{quality: 'optimal', qualitySolver: 'rust'}`는 최소 해법 수 계산 방법은 그대로 두고 배치 품질만 Rust로 증명합니다. 예산과 계측 옵션은 [API 안내](docs/API_REFERENCE.md#minimals)를 참고하세요.

### 최소 해법 수 계산에 시간 제한 두기

`minimals`에서 `sizeSolver: 'auto'`와 `quality: 'bounded'` 또는 `'refine'`을 쓸 때 `sizeTimeLimitMs: 30000`을 추가하면 최소 해법 수 계산에 30초를 배정합니다. 시간은 해법 열거를 마치고 문제를 축소하기 직전부터 재며, 배치 품질 계산도 제외합니다. Rust 탐색은 도중에 끊지 않아 제한 시간을 넘길 수 있습니다.

남은 시간에는 CP-SAT이 증명을 시도합니다. 같은 시간에도 컴퓨터 속도에 따라 증명 여부가 달라질 수 있고, 큰 문제에 긴 시간을 주면 CP-SAT이 메모리를 더 쓸 수 있습니다.

이 옵션을 켜면 `coverCount`개 해법이 성공 케이스를 모두 커버합니다. `sizeProven`이 `true`이면 `minimalCount`와 `sizeLowerBound`가 모두 `coverCount`와 같습니다. `false`이면 최소 해법 수는 `sizeLowerBound` 이상 `coverCount` 이하입니다. 이때는 2↔2 개선만 하고 `qualityProven`은 `false`입니다.

### 주요 반환 필드
- `success`: 필터를 만족한 케이스 수
- `minimalCount`: 증명된 최소 해법 수 K. 시간 제한을 설정하고 증명을 마치지 못했다면 `null`
- `coverageCounts`: 선택된 각 해법의 커버 수 (커버리지 내림차순 표시)
- `fumen`: 결과 Fumen
- `qualityProven`: 배치 품질의 최적 증명 여부
- `diagnostics`: 최소 해법 수 계산(`size`), 배치 품질(`quality`), 선택적 계측(`telemetry`) 결과

## 7. Per-save minimals (`per-save-minimals`)

현재 보드에서 PC에 필요한 미노 수를 `P`라 할 때, 모든 큐 길이는 정확히 `P + 1`이어야 합니다.

```text
remainingCells      = clear * 10 - occupiedCells
piecesNeeded        = remainingCells / 4
expectedQueueLength = piecesNeeded + 1
```

- **단일 큐:** 크기 솔버가 자동이고 제한 탐색 또는 자동·Rust 품질 솔버의 최적 증명을 요청하면, 저장 미노별로 난이도가 가장 낮은 해법을 직접 고를 수 있습니다.
- **`placementQuality`:** 큐가 하나일 때 저장 미노별로 고른 해법의 배치 품질(1~4)입니다. 해법이 없거나 큐가 여러 개면 `null`입니다.
- **다중 큐 패턴:** PC 열거를 공유합니다. 최적 증명 시 Rust와 CP-SAT은 `qualityWorkers`로 정한 워커 수를 공유합니다. `'auto'`는 논리 코어 수의 절반을 내림한 값(최소 1, 최대 4), `1`~`4`는 추가 상한입니다. `0`이면 저장 미노를 하나씩 처리합니다.
- 자동 최적 증명은 저장 미노마다 한 번에 한 엔진만 사용합니다. 개수와 품질이 같은 최적해가 여럿이면 실행마다 선택한 해법이 달라질 수 있습니다.
- `saveRate`의 분모는 PC 성공 케이스 수입니다. 전체 PC 성공률이 100% 미만이어도 PC 성공 케이스 전부에서 T Save가 가능하면 T의 `guaranteed`는 `true`입니다.
- 저장 미노별 결과는 `results[piece].diagnostics`에 `minimals`와 동일한 진단 스키마를 제공합니다.

## 8. 단일 큐 솔버 (`solve-one`, `solve-all`, `per-save-all`)

패턴 문법이 아닌 **정확한 큐 문자열 1개**만 받습니다.

- `solve-one` (길이 `P`): [난이도](#최소-해법-수와-배치-품질)가 가장 낮은 해법 1개를 반환. 난이도가 같으면 둘 수 있는 미노 순서가 많은 해법, 그것도 같으면 정규 키가 앞선 해법을 고릅니다. `placementQuality`는 고른 해법의 배치 품질(1~4)이며, 해법이 없으면 0입니다.
- `solve-all` (길이 `P`): 서로 다른 모든 PC 해법 반환.
- `per-save-all` (길이 `P + 1`): 저장되는 1개 미노별로 모든 해법을 그룹화해 반환.

## 9. Cover (`cover`)

Fumen에 지정한 배치들을 입력 큐/Hold로 실제 배치할 수 있는지 **배치 순서와 착지 도달성(Jstris 180)**까지 검증합니다.

- 지원하는 2~6줄 목표에는 최대 15개 미노가 들어가며, 모두 `batch_wasm.wasm`이 처리합니다.
- 한 페이지에서는 `ezcover`와 마찬가지로 색칠된 칸 전부를 놓아야 할 피스로 봅니다. 이미 쌓인 블록은 회색(`X`)으로 표시하거나 배치 전후를 연속 페이지로 입력하세요.
- 줄 삭제 전 원래 행 좌표로 색칠된 PC 출력 도면도 지원합니다. 목표 높이 위 셀은 오류입니다.
- 연속된 `배치 → 줄 삭제 → 다음 필드` 페이지는 하나의 배치 이력(`spin --split yes` 형태)으로 자동 인식합니다.
- 지원 모드: `normal`, `b2b`, `any`/`tsm`, `tss`, `tsd`, `tst`, `tetris`, `tetris-end`, `1l`~`4l`, `1l-or-pc`~`4l-or-pc`. (`tss`/`tsd`/`tst`는 `solution-finder 1.42`와 동일한 최소 삭제 줄 수 기준)
- `mirror: true`로 좌우 대칭 타깃을 포함할 수 있습니다.

## 10. Cover-percent (`cover-percent`)

각 타깃 도면에 대해 `coverPattern`의 커버율과, 그 도면의 아래 `clear`줄을 회색 보드로 본 `percentPattern`의 PC 성공률을 함께 계산해 정렬합니다.

- 연속 페이지 Fumen도 페이지별 도면으로 나누며, 동일한 도면은 결과에 한 번만 표시합니다.
- `queues`와 `count` 모두 아래 `clear`줄이 꽉 찬 도면을 허용합니다.
- 기본 `queues` 모드와 `count` 모드 모두 미노가 21개를 넘는 유효한 긴 큐를 지원하며, 중복 큐 가중치를 보존합니다.
- 같은 미노가 여러 번 나오는 도면은 색칠된 칸을 미노로 나누는 방법이 여럿일 수 있습니다. 커버율은 그중 하나로라도 만들 수 있는 큐를 모두 세므로 `ezcoverpercent`보다 클 수 있습니다.

## 11. Congruent / Congruent-cover (`congruent`, `congruent-cover`)

- `congruent`: 색칠된 칸을 채움 영역으로 보고 같은 영역을 채우는 대체 배치를 **TETRIO 180** 규칙으로 탐색합니다(`blueGarbage: true`이면 회색 칸도 채움 영역에 포함).
- 두 명령 모두 채울 칸 수가 4의 배수이고 패턴 길이가 `채울 칸 수 / 4` 이상인 페이지만 탐색합니다. 0칸도 허용합니다. 이 조건을 만족하는 페이지가 하나도 없으면 `RangeError`가 발생합니다.
- 다중 페이지 Fumen은 페이지마다 독립적으로 탐색하고 결과를 합칩니다. 한 도면을 미노로 나누는 방법이 여럿이어도 해법 하나로 셉니다. 다른 페이지의 같은 해는 따로 세며, 합계가 `maxSolutions`(기본 `20000`)를 넘으면 `CongruentLimitError`가 발생합니다.
- `congruent-cover`: `congruent`로 찾은 대체 배치에 대해 Jstris 180 `cover`를 이어서 수행합니다(`outputMode`: `'variants'`, `'coverage'`, `'count'`). 실제로 놓을 수 있는 나누기 방법마다 `targets`에 항목이 하나씩 들어갑니다.

## 12. 원본 SFinder에서만 지원하는 옵션과 출력

- `cover`: `--drop`, `--starting-b2b`, `--last-sd`, `--max-softdrop`, `--max-clearline`, `--priority` 및 모든 목표의 교집합인 `AND` 출력은 지원하지 않습니다.
- `percent`에 해당하는 `chance`와 `path`: `--page`, `--drop hard`를 지원하지 않습니다. `path`의 `--reserved yes`도 지원하지 않으며, 색칠된 칸은 이미 찬 칸으로 봅니다.

## 13. 주요 입력 오류

- `clear`가 2~6 범위 밖이거나 목표 높이 위에 블록이 있음
- 잘못된 큐 패턴 또는 단일 큐 명령의 큐 길이 불일치
- `saves` 또는 필터가 있는 `minimals`에서 마지막 bag 정보 누락
- `path`, `chance`, `saves`, `minimals`, `per-save-minimals`에서 빈칸 수가 양의 4의 배수가 아니거나 패턴이 필요한 피스 수보다 짧음 (`per-save-minimals`는 저장할 한 피스까지 포함해 정확히 `빈칸 수 / 4 + 1`개 필요)
- `congruent`, `congruent-cover`에서 채울 칸 수와 패턴 길이 조건을 모두 만족하는 페이지가 하나도 없음
- 최적 증명 이외의 모드에서 자동이 아닌 `qualitySolver` 지정

## 14. 참고 문서

- [README.md](README.md) — 개요 및 빠른 시작
- [docs/API_REFERENCE.md](docs/API_REFERENCE.md) — JS/Worker API 상세 계약
- [docs/SAVE_EXPRESSIONS.md](docs/SAVE_EXPRESSIONS.md) — Save 조건식 문법
- [docs/PER_SAVE_MINIMALS.md](docs/PER_SAVE_MINIMALS.md) — Per-save minimals 상세
- [docs/SINGLE_QUEUE_SOLVER.md](docs/SINGLE_QUEUE_SOLVER.md) — 단일 큐 솔버
- [docs/BATCH_ENGINE.md](docs/BATCH_ENGINE.md) — Cover/Congruent 엔진
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — 내부 아키텍처
