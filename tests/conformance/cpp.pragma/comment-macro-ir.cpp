// [cpp.pragma]/1: '#pragma comment(lib, ...)' and '_Pragma("comment(lib, ...)")'
// macro-expand their operands during compilation and emit ELF
// '!llvm.dependent-libraries' metadata, matching clang. WP-4111.
//@ expect: ir
//@ std: c++20
#define LIBNAME "mylib"
#define KIND lib
#define LPAR (
#define RPAR )
#define STR(x) #x
#define XSTR(x) STR(x)
#define CNT __COUNTER__

int c0 = __COUNTER__;
#pragma comment(lib, LIBNAME)
#pragma comment(KIND, "a" "b")
#pragma comment LPAR KIND, "paren_lib" RPAR
#pragma comment(lib, XSTR(CNT))
#pragma comment(lib)
#pragma comment(lib, "")
_Pragma("comment(lib, LIBNAME)")
int c1 = __COUNTER__;

static_assert(true);
void inside_fn() {
#pragma comment(lib, "in_fn")
}
