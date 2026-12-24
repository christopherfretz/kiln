# Valid redeclarations of a static function that kiln refuses

Found while working on WP-5913, not caused by it. Kiln main 391fc8439, `-std=c++20`, `-fclang-compat=22` and `19` (same result);
clang 22 and 19, g++ 14 and 16.1 compile all six.

| program | form | kiln |
|---|---|---|
| static-h-1 | `static int h();`, then `int h();` in an instantiated function template | "function declared in block scope cannot have 'static' storage class" |
| static-h-6 | `static int h() {...}`, then `int h();` in a generic lambda that is called | the same error |
| static-h-2 | `static int h();`, then `friend int h();` in a class template (instantiated), then the static definition | "static declaration of 'h' follows non-static declaration" |
| static-h-3 | the same, template never instantiated | the same error |
| static-h-4 | friend in an ordinary class, `int h();` in an ordinary block | accepted |
| static-h-5 | definition first, then the friend and a block declaration in a class template | accepted |

The cause is not looked up.
