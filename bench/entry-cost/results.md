# Entry cost: recorded results

What one parse through the library entry costs per recording option, with
the CLI driver's PCH and `import std` paths as the reference
(`kiln-entry-cost`, spec/bench.md "Entry cost", WP-5446).

- **Date:** 2026-12-19. **Commit:** `4b1053ef5` (main) plus this
  harness; no library change.
- **Build:** both measured binaries came from one command,
  `cargo build --release -p kiln_driver --bin kiln --bin kiln-entry-cost -p kiln_entry_cost`
  (the workspace's `release` profile), which wrote `kiln` and
  `kiln-entry-cost` at the same time, before the run.
- **Host:** shared aarch64 Linux machine, 15 CPUs visible, other agents'
  containers running; no `rustc` in this container at any point of the run
  (checked every 2 s; the harness also waits for none before each unit of
  each round). 1-minute load average 1.06-1.40 when each unit of each round
  started (start of the run 1.48 2.20 2.02, end 1.15 1.59 1.80). Median
  run-to-run spread of a row's three wall times: 2.6%; the worst rows
  (APInt `lookups`, `pp-full`, `cli-include`) 14-63%, one slow run each,
  which the median drops.
- **Method:** 3 rounds; every row of every unit once per round, each run
  one process under GNU `time`; each figure is the median of the three.
  `wall ms` is the process's wall clock, `CPU ms` user + system, `peak RSS`
  GNU `time`'s `%M`, `parse ms` the time inside the entry process (overlay
  building and parse; both parses for `all+2parse`). Counts are the first
  round's; they were the same in every round, and every parse had 0
  errors. `all` is a refactoring client's judging parse (written
  references with substitution keys, declaration extents, the full
  preprocessing record, header lookups); `refs+pp+lookups` is the same
  without keys and extents; `map-pass` is written references with keys
  (its pre-image map pass). The substitution keys have no count column.
- **Inputs:** seven units of LLVM 19.1.7 `lib/Support` (`CommandLine`,
  `raw_ostream`, `APInt`, `StringRef`, `JSON`, `YAMLParser`,
  `VirtualFileSystem`), each with its compile command from the LLVM build
  (`-std=c++17 -fno-exceptions -fno-rtti -O3 -DNDEBUG` and LLVM's warning
  flags, `-o`/`-c` dropped, `-fsyntax-only` added), program name
  `clang++-19`, against GCC 14's libstdc++; the edited header is each
  unit's own (`llvm/Support/CommandLine.h`, `llvm/Support/raw_ostream.h`,
  `llvm/ADT/APInt.h`, `llvm/ADT/StringRef.h`, `llvm/Support/JSON.h`,
  `llvm/Support/YAMLParser.h`, `llvm/Support/VirtualFileSystem.h`), and
  the PCH prefix is the unit's leading `#include` block. One `import std`
  unit, `std` (`-std=c++26 -stdlib=libc++`, libc++ 22's `std` module): a
  `main` that counts words with `std::views::split` and prints them with
  `std::println`, after `#include` of a 9-line local header (the edited
  one) that uses `std::map` and `std::ranges`. The command list itself is
  local and not in the repository.

## Table

| unit | row | wall ms | CPU ms | peak RSS MiB | parse ms | rows | spec rows | extents | expansions | inclusions | lookups | files | KiB read | overlaid | loaders fired/registered | notes |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CommandLine | plain | 484 | 470 | 69 | 483 | 0 | 0 | 0 | 0 | 0 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | refs | 575 | 570 | 79 | 573 | 96417 | 14929 | 0 | 0 | 0 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | map-pass | 716 | 710 | 95 | 714 | 96417 | 14929 | 0 | 0 | 0 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | pp-structure | 507 | 500 | 71 | 505 | 0 | 0 | 0 | 0 | 1377 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | pp-full | 516 | 510 | 76 | 514 | 0 | 0 | 0 | 23377 | 1377 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | lookups | 495 | 480 | 73 | 493 | 0 | 0 | 0 | 0 | 0 | 397 | 351 | 4786 | 0 | - |  |
| CommandLine | refs+pp+lookups | 604 | 600 | 89 | 602 | 96417 | 14929 | 0 | 23377 | 1377 | 397 | 351 | 4786 | 0 | - |  |
| CommandLine | all | 812 | 800 | 113 | 811 | 96417 | 14929 | 45202 | 23377 | 1377 | 397 | 351 | 4786 | 0 | - |  |
| CommandLine | all+overlay | 822 | 810 | 113 | 819 | 96417 | 14929 | 45202 | 23377 | 1377 | 397 | 351 | 4786 | 1 | - |  |
| CommandLine | all+lazy | 815 | 800 | 118 | 812 | 96417 | 14929 | 45202 | 23377 | 1377 | 397 | 351 | 4786 | 350 | 350/350 |  |
| CommandLine | all+2parse | 1616 | 1600 | 123 | 1614 | 96417 | 14929 | 45202 | 23377 | 1377 | 397 | 351 | 4786 | 351 | - | 350 files reloaded for the second parse |
| CommandLine | cli | 483 | 480 | 70 | - | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli+refs | 567 | 560 | 80 | - | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli-include | 484 | 480 | 70 | - | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli-pch | 189 | 180 | 68 | - | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli-include+refs | 580 | 570 | 80 | - | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli-pch+refs | 234 | 230 | 77 | - | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | plain | 314 | 300 | 54 | 313 | 0 | 0 | 0 | 0 | 0 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | refs | 360 | 350 | 61 | 359 | 82294 | 6372 | 0 | 0 | 0 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | map-pass | 429 | 420 | 70 | 427 | 82294 | 6372 | 0 | 0 | 0 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | pp-structure | 307 | 290 | 56 | 306 | 0 | 0 | 0 | 0 | 1210 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | pp-full | 331 | 320 | 61 | 329 | 0 | 0 | 0 | 22560 | 1210 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | lookups | 313 | 300 | 58 | 311 | 0 | 0 | 0 | 0 | 0 | 366 | 338 | 4416 | 0 | - |  |
| raw_ostream | refs+pp+lookups | 381 | 370 | 71 | 379 | 82294 | 6372 | 0 | 22560 | 1210 | 366 | 338 | 4416 | 0 | - |  |
| raw_ostream | all | 515 | 500 | 87 | 514 | 82294 | 6372 | 39743 | 22560 | 1210 | 366 | 338 | 4416 | 0 | - |  |
| raw_ostream | all+overlay | 516 | 510 | 87 | 514 | 82294 | 6372 | 39743 | 22560 | 1210 | 366 | 338 | 4416 | 1 | - |  |
| raw_ostream | all+lazy | 524 | 510 | 91 | 520 | 82294 | 6372 | 39743 | 22560 | 1210 | 366 | 338 | 4416 | 337 | 337/337 |  |
| raw_ostream | all+2parse | 1013 | 1010 | 97 | 1011 | 82294 | 6372 | 39743 | 22560 | 1210 | 366 | 338 | 4416 | 338 | - | 337 files reloaded for the second parse |
| raw_ostream | cli | 304 | 300 | 55 | - | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli+refs | 352 | 340 | 62 | - | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli-include | 299 | 280 | 55 | - | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli-pch | 80 | 70 | 54 | - | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli-include+refs | 354 | 340 | 62 | - | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli-pch+refs | 97 | 90 | 63 | - | - | - | - | - | - | - | - | - | - | - |  |
| APInt | plain | 271 | 260 | 54 | 269 | 0 | 0 | 0 | 0 | 0 | 0 | 317 | 4354 | 0 | - |  |
| APInt | refs | 325 | 310 | 61 | 323 | 87457 | 6342 | 0 | 0 | 0 | 0 | 317 | 4354 | 0 | - |  |
| APInt | map-pass | 368 | 360 | 68 | 367 | 87457 | 6342 | 0 | 0 | 0 | 0 | 317 | 4354 | 0 | - |  |
| APInt | pp-structure | 277 | 270 | 56 | 275 | 0 | 0 | 0 | 0 | 1063 | 0 | 317 | 4354 | 0 | - |  |
| APInt | pp-full | 289 | 280 | 62 | 287 | 0 | 0 | 0 | 34104 | 1063 | 0 | 317 | 4354 | 0 | - |  |
| APInt | lookups | 274 | 270 | 58 | 272 | 0 | 0 | 0 | 0 | 0 | 337 | 317 | 4354 | 0 | - |  |
| APInt | refs+pp+lookups | 359 | 350 | 72 | 357 | 87457 | 6342 | 0 | 34104 | 1063 | 337 | 317 | 4354 | 0 | - |  |
| APInt | all | 479 | 470 | 86 | 475 | 87457 | 6342 | 42553 | 34104 | 1063 | 337 | 317 | 4354 | 0 | - |  |
| APInt | all+overlay | 477 | 470 | 86 | 476 | 87457 | 6342 | 42553 | 34104 | 1063 | 337 | 317 | 4354 | 1 | - |  |
| APInt | all+lazy | 482 | 470 | 90 | 479 | 87457 | 6342 | 42553 | 34104 | 1063 | 337 | 317 | 4354 | 316 | 316/316 |  |
| APInt | all+2parse | 947 | 930 | 98 | 945 | 87457 | 6342 | 42553 | 34104 | 1063 | 337 | 317 | 4354 | 317 | - | 316 files reloaded for the second parse |
| APInt | cli | 267 | 260 | 55 | - | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli+refs | 326 | 310 | 62 | - | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli-include | 266 | 260 | 55 | - | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli-pch | 75 | 70 | 55 | - | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli-include+refs | 320 | 310 | 62 | - | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli-pch+refs | 88 | 70 | 63 | - | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | plain | 269 | 260 | 51 | 268 | 0 | 0 | 0 | 0 | 0 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | refs | 318 | 310 | 58 | 316 | 79535 | 5035 | 0 | 0 | 0 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | map-pass | 376 | 370 | 65 | 375 | 79535 | 5035 | 0 | 0 | 0 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | pp-structure | 278 | 270 | 52 | 276 | 0 | 0 | 0 | 0 | 1064 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | pp-full | 286 | 280 | 57 | 285 | 0 | 0 | 0 | 21889 | 1064 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | lookups | 279 | 270 | 54 | 277 | 0 | 0 | 0 | 0 | 0 | 320 | 301 | 4052 | 0 | - |  |
| StringRef | refs+pp+lookups | 348 | 340 | 67 | 347 | 79535 | 5035 | 0 | 21889 | 1064 | 320 | 301 | 4052 | 0 | - |  |
| StringRef | all | 467 | 450 | 80 | 463 | 79535 | 5035 | 37804 | 21889 | 1064 | 320 | 301 | 4052 | 0 | - |  |
| StringRef | all+overlay | 460 | 450 | 80 | 458 | 79535 | 5035 | 37804 | 21889 | 1064 | 320 | 301 | 4052 | 1 | - |  |
| StringRef | all+lazy | 464 | 460 | 84 | 462 | 79535 | 5035 | 37804 | 21889 | 1064 | 320 | 301 | 4052 | 300 | 300/300 |  |
| StringRef | all+2parse | 911 | 900 | 88 | 910 | 79535 | 5035 | 37804 | 21889 | 1064 | 320 | 301 | 4052 | 301 | - | 300 files reloaded for the second parse |
| StringRef | cli | 267 | 260 | 52 | - | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli+refs | 316 | 310 | 59 | - | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli-include | 266 | 260 | 52 | - | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli-pch | 63 | 50 | 51 | - | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli-include+refs | 319 | 310 | 59 | - | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli-pch+refs | 74 | 60 | 59 | - | - | - | - | - | - | - | - | - | - | - |  |
| JSON | plain | 401 | 390 | 67 | 399 | 0 | 0 | 0 | 0 | 0 | 0 | 337 | 4656 | 0 | - |  |
| JSON | refs | 468 | 460 | 76 | 466 | 96632 | 12521 | 0 | 0 | 0 | 0 | 337 | 4656 | 0 | - |  |
| JSON | map-pass | 574 | 560 | 88 | 573 | 96632 | 12521 | 0 | 0 | 0 | 0 | 337 | 4656 | 0 | - |  |
| JSON | pp-structure | 401 | 390 | 68 | 399 | 0 | 0 | 0 | 0 | 1214 | 0 | 337 | 4656 | 0 | - |  |
| JSON | pp-full | 418 | 410 | 75 | 416 | 0 | 0 | 0 | 35392 | 1214 | 0 | 337 | 4656 | 0 | - |  |
| JSON | lookups | 408 | 390 | 71 | 405 | 0 | 0 | 0 | 0 | 0 | 360 | 337 | 4656 | 0 | - |  |
| JSON | refs+pp+lookups | 496 | 490 | 87 | 495 | 96632 | 12521 | 0 | 35392 | 1214 | 360 | 337 | 4656 | 0 | - |  |
| JSON | all | 700 | 680 | 108 | 696 | 96632 | 12521 | 46057 | 35392 | 1214 | 360 | 337 | 4656 | 0 | - |  |
| JSON | all+overlay | 695 | 680 | 108 | 693 | 96632 | 12521 | 46057 | 35392 | 1214 | 360 | 337 | 4656 | 1 | - |  |
| JSON | all+lazy | 695 | 690 | 112 | 693 | 96632 | 12521 | 46057 | 35392 | 1214 | 360 | 337 | 4656 | 336 | 336/336 |  |
| JSON | all+2parse | 1395 | 1390 | 117 | 1392 | 96632 | 12521 | 46057 | 35392 | 1214 | 360 | 337 | 4656 | 337 | - | 336 files reloaded for the second parse |
| JSON | cli | 395 | 380 | 68 | - | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli+refs | 470 | 450 | 77 | - | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli-include | 398 | 390 | 68 | - | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli-pch | 135 | 130 | 66 | - | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli-include+refs | 466 | 460 | 77 | - | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli-pch+refs | 159 | 150 | 75 | - | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | plain | 332 | 320 | 55 | 328 | 0 | 0 | 0 | 0 | 0 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | refs | 384 | 370 | 63 | 382 | 87139 | 7387 | 0 | 0 | 0 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | map-pass | 462 | 450 | 72 | 460 | 87139 | 7387 | 0 | 0 | 0 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | pp-structure | 325 | 320 | 57 | 323 | 0 | 0 | 0 | 0 | 1169 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | pp-full | 339 | 330 | 61 | 337 | 0 | 0 | 0 | 21603 | 1169 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | lookups | 329 | 320 | 58 | 326 | 0 | 0 | 0 | 0 | 0 | 346 | 317 | 4281 | 0 | - |  |
| YAMLParser | refs+pp+lookups | 406 | 400 | 72 | 404 | 87139 | 7387 | 0 | 21603 | 1169 | 346 | 317 | 4281 | 0 | - |  |
| YAMLParser | all | 561 | 550 | 88 | 560 | 87139 | 7387 | 40226 | 21603 | 1169 | 346 | 317 | 4281 | 0 | - |  |
| YAMLParser | all+overlay | 554 | 540 | 88 | 552 | 87139 | 7387 | 40226 | 21603 | 1169 | 346 | 317 | 4281 | 1 | - |  |
| YAMLParser | all+lazy | 559 | 550 | 92 | 557 | 87139 | 7387 | 40226 | 21603 | 1169 | 346 | 317 | 4281 | 316 | 316/316 |  |
| YAMLParser | all+2parse | 1101 | 1090 | 98 | 1099 | 87139 | 7387 | 40226 | 21603 | 1169 | 346 | 317 | 4281 | 317 | - | 316 files reloaded for the second parse |
| YAMLParser | cli | 317 | 310 | 56 | - | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli+refs | 382 | 370 | 64 | - | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli-include | 318 | 310 | 56 | - | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli-pch | 111 | 110 | 55 | - | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli-include+refs | 381 | 370 | 64 | - | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli-pch+refs | 128 | 110 | 65 | - | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | plain | 545 | 540 | 75 | 543 | 0 | 0 | 0 | 0 | 0 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | refs | 647 | 640 | 85 | 645 | 97754 | 17810 | 0 | 0 | 0 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | map-pass | 824 | 810 | 105 | 823 | 97754 | 17810 | 0 | 0 | 0 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | pp-structure | 553 | 540 | 77 | 551 | 0 | 0 | 0 | 0 | 1301 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | pp-full | 575 | 560 | 82 | 572 | 0 | 0 | 0 | 22950 | 1301 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | lookups | 559 | 550 | 79 | 557 | 0 | 0 | 0 | 0 | 0 | 382 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | refs+pp+lookups | 669 | 660 | 94 | 667 | 97754 | 17810 | 0 | 22950 | 1301 | 382 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | all | 926 | 910 | 123 | 924 | 97754 | 17810 | 44059 | 22950 | 1301 | 382 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | all+overlay | 919 | 910 | 123 | 917 | 97754 | 17810 | 44059 | 22950 | 1301 | 382 | 334 | 4677 | 1 | - |  |
| VirtualFileSystem | all+lazy | 926 | 910 | 127 | 923 | 97754 | 17810 | 44059 | 22950 | 1301 | 382 | 334 | 4677 | 333 | 333/333 |  |
| VirtualFileSystem | all+2parse | 1826 | 1810 | 134 | 1823 | 97754 | 17810 | 44059 | 22950 | 1301 | 382 | 334 | 4677 | 334 | - | 333 files reloaded for the second parse |
| VirtualFileSystem | cli | 543 | 530 | 76 | - | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli+refs | 637 | 630 | 86 | - | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli-include | 560 | 550 | 76 | - | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli-pch | 273 | 260 | 74 | - | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli-include+refs | 640 | 630 | 86 | - | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli-pch+refs | 300 | 290 | 83 | - | - | - | - | - | - | - | - | - | - | - |  |
| std | plain | 889 | 880 | 122 | 885 | 0 | 0 | 0 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | refs | 1060 | 1050 | 145 | 1058 | 223784 | 14446 | 0 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | map-pass | 1314 | 1300 | 174 | 1310 | 223784 | 14446 | 0 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | pp-structure | 890 | 880 | 124 | 889 | 0 | 0 | 0 | 0 | 10174 | 0 | 1331 | 8498 | 0 | - |  |
| std | pp-full | 923 | 910 | 141 | 921 | 0 | 0 | 0 | 241046 | 10174 | 0 | 1331 | 8498 | 0 | - |  |
| std | lookups | 894 | 890 | 127 | 892 | 0 | 0 | 0 | 0 | 0 | 1345 | 1331 | 8498 | 0 | - |  |
| std | refs+pp+lookups | 1121 | 1110 | 169 | 1120 | 223784 | 14446 | 0 | 241046 | 10174 | 1345 | 1331 | 8498 | 0 | - |  |
| std | all | 1634 | 1630 | 219 | 1633 | 223784 | 14446 | 86443 | 241046 | 10174 | 1345 | 1331 | 8498 | 0 | - |  |
| std | all+overlay | 1632 | 1620 | 219 | 1630 | 223784 | 14446 | 86443 | 241046 | 10174 | 1345 | 1331 | 8498 | 1 | - |  |
| std | all+lazy | 1653 | 1640 | 229 | 1648 | 223784 | 14446 | 86443 | 241046 | 10174 | 1345 | 1331 | 8498 | 1330 | 1330/1330 |  |
| std | all+2parse | 3248 | 3230 | 239 | 3244 | 223784 | 14446 | 86443 | 241046 | 10174 | 1345 | 1331 | 8498 | 1331 | - | 1330 files reloaded for the second parse |
| std | std-seeded | 913 | 900 | 127 | 911 | 0 | 0 | 0 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | std-seeded+refs | 1110 | 1100 | 150 | 1106 | 223784 | 14446 | 0 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | cli | 913 | 900 | 128 | - | - | - | - | - | - | - | - | - | - | - |  |
| std | cli+refs | 1099 | 1080 | 152 | - | - | - | - | - | - | - | - | - | - | - |  |

## Where the `all` row's records are

Written-reference entries and macro expansions by the file their spelling
is in, and the bytes of the files read: the input, the edited header, and
every other file. A filter to the edited files (input and edited header)
would keep the "edited" share.

| unit | entries in input | entries in edited header | entries elsewhere | edited share | expansions in edited / all | KiB input | KiB edited header | KiB elsewhere |
|---|---|---|---|---|---|---|---|---|
| CommandLine | 4723 | 1785 | 89909 | 6.7% | 65 / 23377 | 95 | 75 | 4614 (349 files) |
| raw_ostream | 1289 | 473 | 80532 | 2.1% | 36 / 22560 | 31 | 27 | 4356 (336 files) |
| APInt | 4454 | 1498 | 81505 | 6.8% | 168 / 34104 | 96 | 79 | 4178 (315 files) |
| StringRef | 863 | 671 | 78001 | 1.9% | 16 / 21889 | 18 | 33 | 4000 (299 files) |
| JSON | 1511 | 1393 | 93728 | 3.0% | 67 / 35392 | 25 | 37 | 4593 (335 files) |
| YAMLParser | 3354 | 465 | 83320 | 4.4% | 21 / 21603 | 74 | 16 | 4189 (315 files) |
| VirtualFileSystem | 5674 | 1161 | 90919 | 7.0% | 43 / 22950 | 99 | 42 | 4535 (332 files) |
| std | 28 | 29 | 223727 | 0.0% | 0 / 241046 | 0 | 0 | 8498 (1329 files) |

## Reading

1. Written references with their substitution keys dominate: `map-pass`
   costs 36-51% more wall time than `plain` (`refs` alone 15-20%, the keys
   13-27% on top of `refs`), and the judging parse `all` costs 64-84% more
   than `plain`, 1.33-1.46x the `refs+pp+lookups` row (21-32% over
   `plain`); so keys and declaration extents together add about a third to
   the old set. `pp-full` adds 2-7%; `pp-structure` and `lookups` are
   within the noise (-2% to +5%). Peak RSS: +7-10 MiB for `refs`,
   +14-30 MiB for `map-pass`, +29-48 MiB for `all` on the LLVM units
   (+23, +52, +97 MiB on `std`).
2. The overlay costs nothing measurable: `all+overlay` and `all+lazy` are
   within 2% of `all`, and every lazy loader registered fired (each
   registered file is one the unit reads); the two-parse pattern costs
   1.96-2.01x one eager-overlay parse, so one parse with lazy loaders saves
   a whole judging parse.
3. A file/range filter could drop at most 93-98% of the written-reference
   entries (the input and edited header hold 1.9-7.0% of them on the LLVM
   units, 57 of 223,784 on `std`; 1.3-4.0% of the bytes read), but entries
   and keys are recorded while the headers are parsed, so the saving is
   bounded by what recording costs: at most the `map-pass` - `plain` gap,
   36-51% of a parse, for the references and keys, and at most the
   `all` - `plain` gap, 64-84%, if every option of the judging parse could
   be filtered.
4. A PCH of the leading `#include` block would save the CLI 51-76% of a
   parse (`cli-pch` against `cli-include`) and 53-77% with written
   references on both (`cli-pch+refs` against `cli-include+refs`), at the
   same peak RSS; the CLI and the entry cost the same on the same command
   (`cli` / `plain` 0.95-1.03). The PCH rows record references without
   keys or extents.
5. Reusing the `import std` cache would save the entry nothing here: the
   entry's key names the program that links it, so it never hits the CLI's
   entries and builds `std` in process, yet a seeded hit (`std-seeded`,
   `std-seeded+refs`) is within 5% of that miss and the CLI's own hit
   (`cli`, `cli+refs`) within 4% of the entry's miss; the seeded hit reads
   the same 1,331 files (8.3 MiB) as the miss. The cause: the cached `std`
   module file is a source capsule that the importer replays (spec/modules.md
   §11.2, §11.11), so a hit costs about a build from source, and the
   declaration image (`-fkiln-bmi-image`) does not reach the cache.

## Keys against extents, and the TU-order snapshot (WP-5452)

The judging parse (`all`) costs 1.33-1.43x the same parse without keys and
extents (`refs+pp+lookups`). The rows `refs+pp+lookups+keys` and
`refs+pp+lookups+extents` split that extra cost, and a profile shows where
it goes.

- **Build:** release, `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only` (the
  workspace's `release` profile plus line tables, so `perf` can attribute
  samples; the table above was measured without them). Base: `cc4ffe470`
  (the WP-5446 harness plus the split rows and the table digests). Head:
  `953a0686c` (the snapshot build below). One build of each, used for
  the split, the profile and the before/after.
- **Method:** as above (3 rounds, one process per run, medians). The split
  ran at 04:57-04:59Z, the before/after at 05:40-05:47Z, base then head,
  both binaries in the same window, load average 1.0-1.1 during it, no
  `rustc` in this container. A second pass of `CommandLine` and `std` in
  the same window moved the base by +2% and +4% and the head by -2% and
  +2%.

### Split (base)

| unit | without keys and extents | `all` | keys (`+keys` - without) | extents (`+extents` - without) |
|---|---|---|---|---|
| CommandLine | 597 | 806 | +144 | +85 |
| raw_ostream | 368 | 497 | +71 | +80 |
| APInt | 351 | 470 | +42 | +83 |
| StringRef | 329 | 451 | +62 | +73 |
| JSON | 484 | 691 | +103 | +108 |
| YAMLParser | 404 | 539 | +69 | +64 |
| VirtualFileSystem | 659 | 897 | +174 | +68 |
| std | 1173 | 1679 | +196 | +239 |

(wall ms, medians of 3.) Keys add 6-30 MiB of peak RSS, extents 6-20 MiB.

### Profile

`perf record` (task-clock, 10 kHz, DWARF call graphs) of `CommandLine` and
`std` in each row, compared by self time and by the frames on the stack:

- **Keys** (`refs` -> `map-pass`: +165 ms on `CommandLine`, +176 ms on
  `std` in the profile): the key code's own time is +57 / +77 ms and its
  callees +38 / +61 ms (hashing +14 / +24 of that). The rest is spread
  over hooks inlined into the semantic passes, allocation and cache
  effects. No function takes more than 5 ms, and keys do not make
  substitution or instantiation do more work. That is about 19 us per
  committed key on both units. Local candidates, none taken (together at
  most ~2% of a parse): FxHash in place of SipHash for the substitution
  table's identity index and per-key maps (3-6 ms on `std`); a memo for
  delegation targets in a key scope's closure walk and the certified walk
  (2-4 ms on `std`).
- **Extents** (`refs+pp+lookups` -> `+extents`: +66 ms on `CommandLine`,
  +268 ms on `std` in the profile): recording the rows costs +4 / +10 ms
  (about 0.1 us per row) and the answer and position records +1 / +2 ms.
  The rest is work that extents switch on when written references are on:
  the namespace layout (spec/ast.md §19.8). Its TU-order snapshot
  (`TuLocOrder::build`) was +51 / +180 ms, the rest of the layout's end of
  unit +4 / +29 ms, and the preprocessor's directive sites and macro
  history +2 / +21 ms. The snapshot walked the whole include chain from
  every location it recorded, with a chain of expansion lookups first.

### Before and after the snapshot build

`TuLocOrder::build` now makes one pass over the expansion entries (each
entry's outermost location from the entry holding its invocation), maps
macro locations through its own sorted vector, and stops an include-chain
walk at a file range already walked with at least as many steps left. The
snapshot is identical: a scratch build compared both builds in place on
675 conformance files, the harness inputs and the 8 units (snapshots of
1.3-27.7 MB as text). Base -> head (wall ms, medians of 3):

| unit | plain | refs | map-pass | refs+extents | refs+pp+lookups | refs+pp+lookups+keys | refs+pp+lookups+extents | all |
|---|---|---|---|---|---|---|---|---|
| CommandLine | 489 -> 488 (-1) | 566 -> 568 (+3) | 704 -> 701 (-3) | 641 -> 587 (-55) | 589 -> 594 (+4) | 729 -> 732 (+3) | 658 -> 615 (-43) | 803 -> 774 (-30) |
| raw_ostream | 310 -> 300 (-10) | 381 -> 353 (-28) | 452 -> 422 (-29) | 419 -> 376 (-43) | 376 -> 376 (+0) | 460 -> 445 (-15) | 435 -> 392 (-43) | 510 -> 471 (-40) |
| APInt | 268 -> 270 (+2) | 321 -> 322 (+1) | 365 -> 368 (+4) | 404 -> 352 (-52) | 351 -> 348 (-4) | 394 -> 395 (+1) | 425 -> 378 (-47) | 474 -> 424 (-51) |
| StringRef | 266 -> 266 (+0) | 314 -> 318 (+4) | 374 -> 370 (-4) | 381 -> 333 (-48) | 338 -> 336 (-2) | 393 -> 398 (+5) | 414 -> 353 (-61) | 460 -> 410 (-50) |
| JSON | 391 -> 393 (+2) | 478 -> 467 (-11) | 569 -> 568 (-1) | 561 -> 511 (-50) | 500 -> 507 (+7) | 604 -> 602 (-2) | 601 -> 533 (-68) | 697 -> 638 (-59) |
| YAMLParser | 322 -> 320 (-2) | 378 -> 379 (+1) | 457 -> 454 (-3) | 455 -> 402 (-53) | 405 -> 406 (+1) | 481 -> 484 (+3) | 474 -> 420 (-54) | 566 -> 493 (-72) |
| VirtualFileSystem | 548 -> 546 (-2) | 647 -> 642 (-6) | 817 -> 814 (-3) | 719 -> 660 (-59) | 668 -> 668 (+0) | 841 -> 855 (+13) | 736 -> 691 (-45) | 915 -> 868 (-47) |
| std | 879 -> 882 (+4) | 1070 -> 1062 (-8) | 1299 -> 1316 (+18) | 1334 -> 1190 (-144) | 1113 -> 1126 (+13) | 1361 -> 1353 (-8) | 1390 -> 1235 (-155) | 1651 -> 1483 (-168) |

| unit | extents cost before (+ext - refs+pp+lookups) | after | all before | all after | all change | RSS all before -> after MiB |
|---|---|---|---|---|---|---|
| CommandLine | +69 | +21 | 803 | 774 | -30 (-3.7%) | 112 -> 113 |
| raw_ostream | +59 | +16 | 510 | 471 | -40 (-7.7%) | 87 -> 87 |
| APInt | +74 | +30 | 474 | 424 | -51 (-10.7%) | 86 -> 86 |
| StringRef | +77 | +17 | 460 | 410 | -50 (-10.9%) | 80 -> 80 |
| JSON | +101 | +26 | 697 | 638 | -59 (-8.5%) | 107 -> 108 |
| YAMLParser | +70 | +14 | 566 | 493 | -72 (-12.8%) | 88 -> 88 |
| VirtualFileSystem | +69 | +23 | 915 | 868 | -47 (-5.1%) | 122 -> 123 |
| std | +277 | +110 | 1651 | 1483 | -168 (-10.2%) | 219 -> 219 |

Rows without extents move by -29..+18 ms, which is noise (`raw_ostream` ran faster on
head in every row, -10 ms without any recording). The digests of the key
and extent tables under the `all` row's options (`kiln-entry-cost digest`)
are the same for base and head:

| unit | keys | extents | keys | substitution rows | extent rows |
|---|---|---|---|---|---|
| CommandLine | `684163ec06999f71` | `ffe3751fd2e3c4ee` | 7618 | 4701 | 45202 |
| raw_ostream | `0736d6303dd58b5f` | `8658d4edadcec1fb` | 3603 | 2115 | 39743 |
| APInt | `eaa42785f7ec3a00` | `e4cde2e6bdd11486` | 1868 | 1118 | 42553 |
| StringRef | `4b641dde3d710611` | `9e421acbc9cad121` | 2810 | 1568 | 37804 |
| JSON | `a6d3294907487b5d` | `5ab265f87d7e04c1` | 5109 | 3059 | 46057 |
| YAMLParser | `9c6c1c8c9199a91b` | `81fe9a0d9f0f7264` | 3703 | 2323 | 40226 |
| VirtualFileSystem | `3b48c084c5bfe8c3` | `9fd16394cefacde4` | 10028 | 6064 | 44059 |
| std | `793e1afe048f4ad3` | `7a26ed2852e2a12c` | 10368 | 5660 | 86443 |

### What the namespace layout still costs

Measured against a scratch build of the head in which the parse never
starts the namespace layout (not in the repository), `all` row only, the
two builds alternating in one window (05:57-06:00Z), wall ms, medians of
3:

| unit | head | no layout | layout cost | % of `all` |
|---|---|---|---|---|
| CommandLine | 766 | 737 | +28 | 3.7% |
| raw_ostream | 461 | 450 | +11 | 2.4% |
| APInt | 423 | 400 | +24 | 5.6% |
| StringRef | 408 | 395 | +13 | 3.2% |
| JSON | 632 | 600 | +32 | 5.0% |
| YAMLParser | 492 | 478 | +14 | 2.8% |
| VirtualFileSystem | 869 | 842 | +27 | 3.1% |
| std | 1514 | 1367 | +147 | 9.7% |

That covers everything the layout does: its recording hooks, directive
sites and macro history, and the end of unit with the snapshot. A second
pass of both builds in the same window gave 7.9-12.9%, with the head
5-8% slower than in the first pass and the scratch build 0-3%, so the
first pass is the one reported. Without the layout peak RSS is 3-4 MiB
lower on the LLVM units and 12 MiB on `std`, and the key and extent
table digests are unchanged. Only the namespace views read the layout
(spec/ast.md §4.3.1).

## Declining the layout (WP-5457)

The `all-no-layout` row is the judging parse (`all`) with `ns_layout`
off, so the parse never begins the namespace layout (spec/ast.md §4.3.1
"Declined layout"). It measures, from the repository, what the scratch
build in the previous section measured.

- **Build:** release, `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`.
  Base: `960d4c767` (main, with the WP-5452 snapshot build). Head: the
  WP-5457 branch. Each binary built once, before the run.
- **Method:** 11 passes, 09:41-09:52Z. Each pass ran the base's `all` row
  and the head's `all` and `all-no-layout` rows over the 8 units, one
  round each, one process per run. Base and head alternated which went
  first. Every figure is a median of 11. The 1-minute load average fell
  from 2.3 to 1.0 during the run (other agents' containers), and no
  `rustc` ran in this container. Each count column was the same in every
  pass, for both builds and both rows. The wall-time interquartile range
  of a cell is 1-9% of its median.

### Default path, base -> head (`all`)

| unit | wall ms | CPU ms | peak RSS MiB |
|---|---|---|---|
| CommandLine | 769 -> 767 (-0.3%) | 760 -> 750 | 112.8 -> 113.2 |
| raw_ostream | 476 -> 471 (-0.9%) | 470 -> 460 | 86.8 -> 86.9 |
| APInt | 431 -> 431 (+0.0%) | 420 -> 420 | 85.7 -> 85.9 |
| StringRef | 415 -> 416 (+0.1%) | 410 -> 400 | 80.1 -> 80.2 |
| JSON | 641 -> 636 (-0.7%) | 630 -> 620 | 107.5 -> 107.6 |
| YAMLParser | 503 -> 493 (-1.9%) | 490 -> 490 | 87.9 -> 88.1 |
| VirtualFileSystem | 919 -> 870 (-5.3%) | 910 -> 860 | 122.6 -> 122.7 |
| std | 1504 -> 1497 (-0.5%) | 1490 -> 1480 | 219.3 -> 219.6 |

The head is never slower than the base by more than 1 ms (+0.1%) of wall
time, and its CPU time is never higher. GNU `time` reports CPU in 10 ms
steps. Peak RSS is 0.1-0.4 MiB higher (+0.1-0.3%). The faster medians are
noise, since the default path runs the same code. The digests of every
table are the same for base and head, and so are the dumps (the
`written_refs` goldens).

### The layout declined, `all` -> `all-no-layout` (head)

| unit | wall ms | saving | CPU ms | peak RSS MiB | saving |
|---|---|---|---|---|---|
| CommandLine | 767 -> 754 | 13 (1.7%) | 750 -> 750 | 113.2 -> 109.4 | 3.7 (3.3%) |
| raw_ostream | 471 -> 462 | 9 (1.9%) | 460 -> 450 | 86.9 -> 83.4 | 3.5 (4.0%) |
| APInt | 431 -> 408 | 23 (5.4%) | 420 -> 400 | 85.9 -> 81.9 | 3.9 (4.6%) |
| StringRef | 416 -> 404 | 12 (2.8%) | 400 -> 390 | 80.2 -> 77.1 | 3.1 (3.9%) |
| JSON | 636 -> 610 | 26 (4.0%) | 620 -> 600 | 107.6 -> 103.4 | 4.2 (3.9%) |
| YAMLParser | 493 -> 494 | -1 (-0.2%) | 490 -> 480 | 88.1 -> 84.8 | 3.3 (3.7%) |
| VirtualFileSystem | 870 -> 860 | 9 (1.1%) | 860 -> 850 | 122.7 -> 119.6 | 3.2 (2.6%) |
| std | 1497 -> 1391 | 106 (7.1%) | 1480 -> 1380 | 219.6 -> 206.8 | 12.8 (5.8%) |

Declining the layout saves 0-5% of the judging parse's wall time on the
LLVM units, which is within the noise on `YAMLParser`, and 7% on `std`.
It saves 3-4 MiB of peak RSS on the LLVM units and 13 MiB on `std`. That
is somewhat less than the scratch build's 2.4-9.7%, which had 3 runs in a
different window. With the layout declined, the `--more` digests (the
key, extent and written-reference row tables, the preprocessing record,
the lookup log and the using-directive witness answers) are the same as
with it on all 8 units, the 675 conformance `written_refs` files and the
harness inputs.
