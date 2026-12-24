extern "C++" extern const int v;
struct S { int x; };
inline const S s = {__builtin_constant_p(v) ? 1 : 3};
inline const int a[1] = {__builtin_constant_p(v) ? 1 : 3};
inline const int i = __builtin_constant_p(v) ? 1 : 3;
