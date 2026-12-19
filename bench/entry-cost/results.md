# Entry cost: recorded results

What one parse through the library entry costs per recording option, with
the CLI driver's PCH and `import std` paths as the reference
(`kiln-entry-cost`, spec/bench.md "Entry cost", WP-5446).

- **Date:** 2026-12-19. **Commit:** `4b1053ef5` (main) plus this
  harness; no library change.
- **Build:** `cargo build --release -p kiln_driver --bin kiln -p kiln_entry_cost`
  (thin LTO, the workspace's `release` profile).
- **Host:** shared aarch64 Linux machine, 15 CPUs visible, other agents'
  containers running; no `rustc` in this container during the run (the
  harness waits for none before each unit of each round). 1-minute load
  average 1.07-1.42 over the run (start 1.38 1.56 1.10, end 1.07 1.36 1.10,
  sampled before each unit of each round). Median run-to-run spread of a
  row's three wall times: 3.4%; the worst rows (VirtualFileSystem
  `cli-include`, `cli-include+refs`, `cli-pch`) 29-52%, one slow run each,
  which the median drops.
- **Method:** 3 rounds; every row of every unit once per round, each run
  one process under GNU `time`; each figure is the median of the three.
  `wall ms` is the process's wall clock, `CPU ms` user + system, `peak RSS`
  GNU `time`'s `%M`, `parse ms` the time inside the entry process (overlay
  building and parse; both parses for `all+2parse`). Counts are the first
  round's; they were the same in every round, and every parse had 0
  errors.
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

| unit | row | wall ms | CPU ms | peak RSS MiB | parse ms | rows | spec rows | expansions | inclusions | lookups | files | KiB read | overlaid | loaders fired/registered | notes |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| CommandLine | plain | 479 | 470 | 69 | 478 | 0 | 0 | 0 | 0 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | refs | 567 | 550 | 79 | 565 | 96417 | 14929 | 0 | 0 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | pp-structure | 481 | 470 | 71 | 479 | 0 | 0 | 0 | 1377 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | pp-full | 507 | 490 | 76 | 505 | 0 | 0 | 23377 | 1377 | 0 | 351 | 4786 | 0 | - |  |
| CommandLine | lookups | 484 | 470 | 73 | 482 | 0 | 0 | 0 | 0 | 397 | 351 | 4786 | 0 | - |  |
| CommandLine | all | 605 | 590 | 89 | 604 | 96417 | 14929 | 23377 | 1377 | 397 | 351 | 4786 | 0 | - |  |
| CommandLine | all+overlay | 592 | 580 | 89 | 590 | 96417 | 14929 | 23377 | 1377 | 397 | 351 | 4786 | 1 | - |  |
| CommandLine | all+lazy | 594 | 580 | 94 | 591 | 96417 | 14929 | 23377 | 1377 | 397 | 351 | 4786 | 350 | 350/350 |  |
| CommandLine | all+2parse | 1173 | 1160 | 101 | 1171 | 96417 | 14929 | 23377 | 1377 | 397 | 351 | 4786 | 351 | - | 350 files reloaded for the second parse |
| CommandLine | cli | 479 | 470 | 70 | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli+refs | 567 | 560 | 80 | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli-include | 488 | 480 | 70 | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli-pch | 185 | 170 | 68 | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli-include+refs | 582 | 580 | 80 | - | - | - | - | - | - | - | - | - | - |  |
| CommandLine | cli-pch+refs | 234 | 230 | 77 | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | plain | 301 | 290 | 54 | 299 | 0 | 0 | 0 | 0 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | refs | 355 | 350 | 61 | 353 | 82294 | 6372 | 0 | 0 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | pp-structure | 301 | 290 | 56 | 300 | 0 | 0 | 0 | 1210 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | pp-full | 319 | 310 | 61 | 318 | 0 | 0 | 22560 | 1210 | 0 | 338 | 4416 | 0 | - |  |
| raw_ostream | lookups | 302 | 290 | 58 | 301 | 0 | 0 | 0 | 0 | 366 | 338 | 4416 | 0 | - |  |
| raw_ostream | all | 373 | 370 | 71 | 371 | 82294 | 6372 | 22560 | 1210 | 366 | 338 | 4416 | 0 | - |  |
| raw_ostream | all+overlay | 375 | 360 | 71 | 373 | 82294 | 6372 | 22560 | 1210 | 366 | 338 | 4416 | 1 | - |  |
| raw_ostream | all+lazy | 377 | 370 | 76 | 375 | 82294 | 6372 | 22560 | 1210 | 366 | 338 | 4416 | 337 | 337/337 |  |
| raw_ostream | all+2parse | 748 | 740 | 83 | 746 | 82294 | 6372 | 22560 | 1210 | 366 | 338 | 4416 | 338 | - | 337 files reloaded for the second parse |
| raw_ostream | cli | 296 | 290 | 55 | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli+refs | 349 | 330 | 62 | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli-include | 300 | 280 | 55 | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli-pch | 77 | 70 | 54 | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli-include+refs | 347 | 340 | 62 | - | - | - | - | - | - | - | - | - | - |  |
| raw_ostream | cli-pch+refs | 91 | 80 | 63 | - | - | - | - | - | - | - | - | - | - |  |
| APInt | plain | 265 | 250 | 54 | 264 | 0 | 0 | 0 | 0 | 0 | 317 | 4354 | 0 | - |  |
| APInt | refs | 323 | 310 | 61 | 322 | 87457 | 6342 | 0 | 0 | 0 | 317 | 4354 | 0 | - |  |
| APInt | pp-structure | 275 | 270 | 56 | 274 | 0 | 0 | 0 | 1063 | 0 | 317 | 4354 | 0 | - |  |
| APInt | pp-full | 286 | 280 | 62 | 285 | 0 | 0 | 34104 | 1063 | 0 | 317 | 4354 | 0 | - |  |
| APInt | lookups | 272 | 260 | 58 | 270 | 0 | 0 | 0 | 0 | 337 | 317 | 4354 | 0 | - |  |
| APInt | all | 346 | 340 | 72 | 344 | 87457 | 6342 | 34104 | 1063 | 337 | 317 | 4354 | 0 | - |  |
| APInt | all+overlay | 345 | 330 | 72 | 343 | 87457 | 6342 | 34104 | 1063 | 337 | 317 | 4354 | 1 | - |  |
| APInt | all+lazy | 350 | 340 | 76 | 348 | 87457 | 6342 | 34104 | 1063 | 337 | 317 | 4354 | 316 | 316/316 |  |
| APInt | all+2parse | 688 | 680 | 83 | 686 | 87457 | 6342 | 34104 | 1063 | 337 | 317 | 4354 | 317 | - | 316 files reloaded for the second parse |
| APInt | cli | 263 | 250 | 55 | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli+refs | 317 | 310 | 62 | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli-include | 269 | 260 | 55 | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli-pch | 73 | 60 | 55 | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli-include+refs | 318 | 310 | 62 | - | - | - | - | - | - | - | - | - | - |  |
| APInt | cli-pch+refs | 92 | 80 | 63 | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | plain | 267 | 250 | 51 | 263 | 0 | 0 | 0 | 0 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | refs | 314 | 300 | 58 | 313 | 79535 | 5035 | 0 | 0 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | pp-structure | 266 | 260 | 52 | 264 | 0 | 0 | 0 | 1064 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | pp-full | 281 | 270 | 57 | 280 | 0 | 0 | 21889 | 1064 | 0 | 301 | 4052 | 0 | - |  |
| StringRef | lookups | 272 | 260 | 54 | 270 | 0 | 0 | 0 | 0 | 320 | 301 | 4052 | 0 | - |  |
| StringRef | all | 337 | 330 | 67 | 335 | 79535 | 5035 | 21889 | 1064 | 320 | 301 | 4052 | 0 | - |  |
| StringRef | all+overlay | 336 | 330 | 67 | 334 | 79535 | 5035 | 21889 | 1064 | 320 | 301 | 4052 | 1 | - |  |
| StringRef | all+lazy | 344 | 330 | 71 | 341 | 79535 | 5035 | 21889 | 1064 | 320 | 301 | 4052 | 300 | 300/300 |  |
| StringRef | all+2parse | 668 | 660 | 75 | 666 | 79535 | 5035 | 21889 | 1064 | 320 | 301 | 4052 | 301 | - | 300 files reloaded for the second parse |
| StringRef | cli | 266 | 260 | 52 | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli+refs | 313 | 300 | 59 | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli-include | 261 | 250 | 52 | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli-pch | 62 | 50 | 51 | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli-include+refs | 315 | 300 | 59 | - | - | - | - | - | - | - | - | - | - |  |
| StringRef | cli-pch+refs | 72 | 60 | 59 | - | - | - | - | - | - | - | - | - | - |  |
| JSON | plain | 393 | 380 | 67 | 391 | 0 | 0 | 0 | 0 | 0 | 337 | 4656 | 0 | - |  |
| JSON | refs | 463 | 450 | 76 | 461 | 96632 | 12521 | 0 | 0 | 0 | 337 | 4656 | 0 | - |  |
| JSON | pp-structure | 395 | 380 | 68 | 393 | 0 | 0 | 0 | 1214 | 0 | 337 | 4656 | 0 | - |  |
| JSON | pp-full | 408 | 400 | 75 | 407 | 0 | 0 | 35392 | 1214 | 0 | 337 | 4656 | 0 | - |  |
| JSON | lookups | 394 | 390 | 70 | 392 | 0 | 0 | 0 | 0 | 360 | 337 | 4656 | 0 | - |  |
| JSON | all | 490 | 480 | 87 | 489 | 96632 | 12521 | 35392 | 1214 | 360 | 337 | 4656 | 0 | - |  |
| JSON | all+overlay | 491 | 480 | 87 | 490 | 96632 | 12521 | 35392 | 1214 | 360 | 337 | 4656 | 1 | - |  |
| JSON | all+lazy | 493 | 490 | 92 | 491 | 96632 | 12521 | 35392 | 1214 | 360 | 337 | 4656 | 336 | 336/336 |  |
| JSON | all+2parse | 990 | 980 | 96 | 988 | 96632 | 12521 | 35392 | 1214 | 360 | 337 | 4656 | 337 | - | 336 files reloaded for the second parse |
| JSON | cli | 388 | 380 | 68 | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli+refs | 467 | 450 | 77 | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli-include | 393 | 380 | 68 | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli-pch | 134 | 120 | 66 | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli-include+refs | 465 | 460 | 77 | - | - | - | - | - | - | - | - | - | - |  |
| JSON | cli-pch+refs | 160 | 150 | 75 | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | plain | 316 | 300 | 55 | 314 | 0 | 0 | 0 | 0 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | refs | 380 | 370 | 63 | 378 | 87139 | 7387 | 0 | 0 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | pp-structure | 316 | 310 | 57 | 314 | 0 | 0 | 0 | 1169 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | pp-full | 336 | 320 | 61 | 334 | 0 | 0 | 21603 | 1169 | 0 | 317 | 4281 | 0 | - |  |
| YAMLParser | lookups | 320 | 310 | 58 | 319 | 0 | 0 | 0 | 0 | 346 | 317 | 4281 | 0 | - |  |
| YAMLParser | all | 399 | 390 | 72 | 397 | 87139 | 7387 | 21603 | 1169 | 346 | 317 | 4281 | 0 | - |  |
| YAMLParser | all+overlay | 398 | 390 | 72 | 397 | 87139 | 7387 | 21603 | 1169 | 346 | 317 | 4281 | 1 | - |  |
| YAMLParser | all+lazy | 408 | 400 | 77 | 406 | 87139 | 7387 | 21603 | 1169 | 346 | 317 | 4281 | 316 | 316/316 |  |
| YAMLParser | all+2parse | 843 | 830 | 82 | 841 | 87139 | 7387 | 21603 | 1169 | 346 | 317 | 4281 | 317 | - | 316 files reloaded for the second parse |
| YAMLParser | cli | 325 | 320 | 56 | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli+refs | 381 | 370 | 64 | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli-include | 317 | 310 | 56 | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli-pch | 108 | 100 | 55 | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli-include+refs | 383 | 370 | 64 | - | - | - | - | - | - | - | - | - | - |  |
| YAMLParser | cli-pch+refs | 128 | 110 | 65 | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | plain | 587 | 580 | 75 | 585 | 0 | 0 | 0 | 0 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | refs | 645 | 630 | 84 | 643 | 97754 | 17810 | 0 | 0 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | pp-structure | 555 | 550 | 77 | 553 | 0 | 0 | 0 | 1301 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | pp-full | 577 | 570 | 82 | 575 | 0 | 0 | 22950 | 1301 | 0 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | lookups | 554 | 540 | 79 | 553 | 0 | 0 | 0 | 0 | 382 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | all | 680 | 670 | 94 | 678 | 97754 | 17810 | 22950 | 1301 | 382 | 334 | 4677 | 0 | - |  |
| VirtualFileSystem | all+overlay | 682 | 670 | 94 | 680 | 97754 | 17810 | 22950 | 1301 | 382 | 334 | 4677 | 1 | - |  |
| VirtualFileSystem | all+lazy | 666 | 660 | 99 | 663 | 97754 | 17810 | 22950 | 1301 | 382 | 334 | 4677 | 333 | 333/333 |  |
| VirtualFileSystem | all+2parse | 1320 | 1310 | 110 | 1317 | 97754 | 17810 | 22950 | 1301 | 382 | 334 | 4677 | 334 | - | 333 files reloaded for the second parse |
| VirtualFileSystem | cli | 584 | 570 | 76 | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli+refs | 683 | 670 | 86 | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli-include | 574 | 560 | 76 | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli-pch | 283 | 270 | 74 | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli-include+refs | 682 | 670 | 86 | - | - | - | - | - | - | - | - | - | - |  |
| VirtualFileSystem | cli-pch+refs | 326 | 320 | 83 | - | - | - | - | - | - | - | - | - | - |  |
| std | plain | 923 | 910 | 122 | 922 | 0 | 0 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | refs | 1109 | 1100 | 145 | 1108 | 223784 | 14446 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | pp-structure | 936 | 920 | 124 | 934 | 0 | 0 | 0 | 10174 | 0 | 1331 | 8498 | 0 | - |  |
| std | pp-full | 966 | 960 | 141 | 964 | 0 | 0 | 241046 | 10174 | 0 | 1331 | 8498 | 0 | - |  |
| std | lookups | 937 | 920 | 128 | 935 | 0 | 0 | 0 | 0 | 1345 | 1331 | 8498 | 0 | - |  |
| std | all | 1167 | 1150 | 169 | 1166 | 223784 | 14446 | 241046 | 10174 | 1345 | 1331 | 8498 | 0 | - |  |
| std | all+overlay | 1174 | 1160 | 169 | 1173 | 223784 | 14446 | 241046 | 10174 | 1345 | 1331 | 8498 | 1 | - |  |
| std | all+lazy | 1205 | 1200 | 179 | 1201 | 223784 | 14446 | 241046 | 10174 | 1345 | 1331 | 8498 | 1330 | 1330/1330 |  |
| std | all+2parse | 2340 | 2330 | 191 | 2337 | 223784 | 14446 | 241046 | 10174 | 1345 | 1331 | 8498 | 1331 | - | 1330 files reloaded for the second parse |
| std | std-seeded | 940 | 930 | 127 | 936 | 0 | 0 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | std-seeded+refs | 1090 | 1080 | 150 | 1087 | 223784 | 14446 | 0 | 0 | 0 | 1331 | 8498 | 0 | - |  |
| std | cli | 913 | 910 | 128 | - | - | - | - | - | - | - | - | - | - |  |
| std | cli+refs | 1112 | 1100 | 151 | - | - | - | - | - | - | - | - | - | - |  |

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

1. Written references dominate: `refs` adds 18-22% wall time to `plain` on
   six of the seven LLVM units (10% on VirtualFileSystem, whose `plain`
   median is high against its own `pp-structure` and `lookups` rows) and 20% on
   `std`, and 7-10 MiB of peak RSS (23 MiB on `std`); `pp-full` adds
   4-8%, `pp-structure` and `lookups` are within the noise (-6% to +4%), and
   `all` adds 24-31% (16% on VirtualFileSystem).
2. The overlay costs nothing measurable: `all+overlay` and `all+lazy` are
   within 3% of `all`, and every lazy loader registered fired (each
   registered file is one the unit reads); the two-parse pattern costs
   1.94-2.12x one eager-overlay parse, so one parse with lazy loaders saves
   a whole parse.
3. A file/range filter on written references could drop at most 93-98% of
   the entries (the input and edited header hold 1.9-7.0% of them on the
   LLVM units, 57 of 223,784 on `std`; 1.3-4.0% of the bytes read), but
   entries are recorded while the headers are parsed, so the saving is
   bounded by what recording costs: at most the `refs` - `plain` gap,
   10-22% of a parse and 7-10 MiB of RSS on the LLVM units.
4. A PCH of the leading `#include` block would save the entry the most:
   the CLI's `cli-pch` is 51-76% faster than `cli-include`, and 52-77%
   with written references on both (`cli-pch+refs` against
   `cli-include+refs`), at the same peak RSS; the CLI and the entry cost the
   same on the same command (`cli` / `plain` 0.98-1.03).
5. Reusing the `import std` cache would save the entry nothing here: the
   entry's key names the program that links it, so it never hits the CLI's
   entries and builds `std` in process, yet a seeded hit (`std-seeded`,
   `std-seeded+refs`) is within 2% of that miss and the CLI's own hit
   (`cli`, `cli+refs`) within 1% of the entry's miss; the seeded hit reads
   the same 1,331 files (8.3 MiB) as the miss.
