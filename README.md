# A call of a function with a dependent exception specification leaves its reader uncertified

Main 391fc8439. Command: `kiln++ --target=x86_64-unknown-linux-gnu -std=c++20 -fclang-compat=<22|19> -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs <file>`
For `std-movable.cpp` add `--gcc-install-dir=<GCC 13 install dir>` (libstdc++ 13). The key line of the concept, per program and level:

```
object-plain 22: keys  key=sat:S@1:160<old::X> rows=1 unaccounted=0 cert=1
object-plain 19: keys  key=sat:S@1:160<old::X> rows=1 unaccounted=0 cert=1
object-noexcept 22: keys  key=sat:S@1:184<old::X> rows=1 unaccounted=1 cert=0
object-noexcept 19: keys  key=sat:S@1:184<old::X> rows=1 unaccounted=1 cert=0
object-constraint 22: keys  key=sat:S@1:185<old::X> rows=1 unaccounted=0 cert=1
object-constraint 19: keys  key=sat:S@1:185<old::X> rows=1 unaccounted=0 cert=1
function-noexcept 22: keys  key=sat:S@1:126<old::X> rows=1 unaccounted=1 cert=0
function-noexcept 19: keys  key=sat:S@1:126<old::X> rows=1 unaccounted=1 cert=0
function-noexcept-true 22: keys  key=sat:S@1:117<old::X> rows=1 unaccounted=0 cert=1
function-noexcept-true 19: keys  key=sat:S@1:117<old::X> rows=1 unaccounted=0 cert=1
function-noexcept-call 22: keys  key=sat:S@1:176<old::X> rows=1 unaccounted=1 cert=0
function-noexcept-call 19: keys  key=sat:S@1:176<old::X> rows=1 unaccounted=1 cert=0
compound-requirement 22: keys  key=sat:S@1:126<old::X> rows=1 unaccounted=1 cert=0
compound-requirement 19: keys  key=sat:S@1:126<old::X> rows=1 unaccounted=1 cert=0
class-template-member 22: keys  key=sat:S@1:137<old::X> rows=1 unaccounted=1 cert=0
class-template-member 19: keys  key=sat:S@1:137<old::X> rows=1 unaccounted=1 cert=0
std-movable 22: keys  key=sat:std::movable@concepts:263:13<old::X> rows=0 unaccounted=0 cert=0
std-movable 22: keys  key=sat:std::swappable@concepts:248:13<old::X> rows=1 unaccounted=1 cert=0
std-movable 19: keys  key=sat:std::movable@concepts:263:13<old::X> rows=0 unaccounted=0 cert=0
std-movable 19: keys  key=sat:std::swappable@concepts:248:13<old::X> rows=1 unaccounted=1 cert=0
```
