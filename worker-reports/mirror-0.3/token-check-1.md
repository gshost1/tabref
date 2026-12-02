# 0.3 token check, pass 1

Measured after checkpoint `d41e64c` with local Chrome and the `bench/dev` server
at seed 0. No model or tokenizer was used. The two public HTML snippets and the
PyPI JSON subset were served from `bench/dev/tests/fixtures`, not fetched from
the live sites. The table covers each local HTML page template once (plus the
manager profile visited by the directory task), not every record or query
variant. API responses and 404s are not benchmark pages.

Each cell is **Unicode characters / whitespace-delimited words** in the complete
successful stdout, including its final newline in the character count. Views are
explicit `--format 0.2 snap` vs `--format 0.3 see`. Actions use 0.2's
`click`/`fill` vs 0.3's `do 'click …'`/`do 'fill …'`. For each measurement
the dev state was reset and the starting page reopened. Each measured action
followed the corresponding view. The token-name fill also opened the revoke
dialog first; its preparatory click is not included in the fill count. No token
was revoked.

| Page | Click / fill target | 0.2 snap | 0.3 see | 0.2 click | 0.3 click | 0.2 fill | 0.3 fill |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `/` | First Clinic link / — | 520 / 78 | 490 / 76 | 641 / 93 | 683 / 101 | — | — |
| `/clinic/` (dw1) | Book an appointment / — | 608 / 91 | 587 / 86 | 1445 / 221 | 1498 / 230 | — | — |
| `/clinic/doctors` | Clinic / — | 1042 / 144 | 1020 / 139 | 633 / 93 | 683 / 101 | — | — |
| `/clinic/book` | Book appointment (empty form) / Patient full name | 1431 / 217 | 1385 / 213 | 2536 / 402 | 2383 / 371 | 48 / 8 | 1500 / 230 |
| `/clinic/booked/0` | Clinic / — | 425 / 61 | 392 / 56 | 641 / 93 | 683 / 101 | — | — |
| `/ops/shipments` (dw2) | Weight / Filter shipments | 2331 / 385 | 2317 / 381 | 581 / 83 | 2408 / 400 | 648 / 93 | 2436 / 407 |
| `/console` | API tokens / — | 441 / 59 | 427 / 57 | 1668 / 267 | 1710 / 274 | — | — |
| `/console/tokens` (dw3) | First Revoke / Token name | 1647 / 264 | 1608 / 259 | 221 / 34 | 1848 / 294 | 33 / 6 | 1870 / 299 |
| `/console/notifications` (dw4) | Deploy failed: Email / — | 1688 / 252 | 1639 / 247 | 100 / 16 | 1743 / 262 | — | — |
| `/desk/` (dw5) | Search / Search tickets | 2336 / 349 | 2282 / 343 | 2356 / 351 | 2362 / 355 | 64 / 9 | 2416 / 363 |
| `/desk/ticket/47367` | Back to tickets / Message (iframe) | 840 / 119 | 896 / 119 | 2362 / 353 | 2368 / 358 | 38 / 6 | 985 / 134 |
| `/desk/ticket/47367/composer` | Submit (empty message) / Message | 345 / 50 | 373 / 49 | 442 / 67 | 524 / 70 | 38 / 6 | 462 / 64 |
| `/people/` (dw6) | First listed employee / — | 2509 / 409 | 2536 / 362 | 1552 / 248 | 1613 / 257 | — | — |
| Employee profile | People / — | 1514 / 243 | 1510 / 242 | 2526 / 411 | 2625 / 376 | — | — |
| Manager profile | People / — | 2186 / 353 | 2171 / 352 | 2526 / 411 | 2625 / 376 | — | — |
| `/cms/` (dw7) | Seed's target post / — | 1837 / 287 | 1793 / 281 | 1022 / 134 | 1108 / 148 | — | — |
| `/cms/posts/934/edit` | Remove tag mobile / Title | 984 / 130 | 953 / 129 | 68 / 10 | 979 / 134 | 61 / 8 | 1004 / 140 |
| `pypi_requests_subset.json` (dp1) | — / — | 1052 / 107 | 954 / 65 | — | — | — | — |
| `itertools_batched_snippet.html` (dp2) | Link to this definition / — | 1382 / 198 | 1390 / 183 | 66 / 4 | 1539 / 196 | — | — |
| `rfc9110_418_snippet.html` (dp3) | 418 (Unused) / — | 2078 / 318 | 2271 / 347 | 68 / 5 | 2416 / 361 | — | — |
| **Total (20 views, 19 clicks, 7 fills per format)** | | **27196 / 4114** | **26994 / 3986** | **21454 / 3296** | **31798 / 4765** | **930 / 136** | **10673 / 1637** |

Combined across the 46 replies per format: **49,580 chars / 7,546 words** in
0.2 vs **69,465 chars / 10,388 words** in 0.3.

The 0.3 surface still uses the LegacyEngine stand-in: the 0.3 deltas are full
views, so the action reply counts are not representative of the intended 0.3
delta output.
