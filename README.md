Each case: `mN.cppm` (module), `uN.cpp` (importer), `hN.h` (header both include). Build the module file and
object from `mN.cppm`, the object from `uN.cpp` with `-fmodule-file=mN=...`, link, run. C++20.

Results at levels 22 and 19 on main 074b58d6d:

| N | what differs | right | main |
|---|---|---|---|
| 1 | static function, equal tokens, `T` bound differently | 21 | 11 |
| 2 | static function, equal tokens, another overload set | 21 | 11 |
| 3 | inline variable, the module's one is in its purview | 53 | 78 |
| 4 | invalid importer (`T` not declared) | an error | accepted |
| 5 | `using a::T;` and `using b::T;` | 21 | rejected, "conflicts with declaration already in scope" |
| 6 | `namespace N = a;` and `namespace N = b;` | 21 | rejected, "redefinition of 'N' as an alias" |
| 7 | `int over(T); using U = T;`, `using T = int` / `char` | 21 14 | rejected, "type alias redefinition with different types" |

"Right" is what clang 22 and clang 19 both print. In 5 to 7 the module's names are in its global module
fragment and not exported, so the importer cannot see them.
