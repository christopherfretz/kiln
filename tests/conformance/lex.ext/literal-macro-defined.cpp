// [lex.ext], [cpp.replace]. Check the definition at lexing time, even without expansion.
//@ expect: compile-ok
//@ std: c++17
//@ skip(clang): a defined macro after a literal is an error by default
//@ strict-diags
//@ diag: 16:19 warning "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 17:19 warning "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 20:23 warning "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 21:23 warning "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 23:24 warning "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 25:12 warning "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 27:23 warning "invalid suffix on literal; C++11 requires a space between literal and identifier"
//@ diag: 28:20 warning "invalid suffix on literal; C++11 requires a space between literal and identifier"

#define FMT "lu"
#define UNUSED "%"FMT
#define FORMAT "%"FMT
const char *a = FORMAT;
#define ID(x) x
const char *b = ID("%"FMT);
const char *c = R"(%)"FMT;
#define WIDE L"lu"
const wchar_t *d = L"%"WIDE;
#define ADD + 2
int i = 'a'ADD;
#define FUN() "lu"
#define NOT_CALLED "%"FUN
const char *e = "%"FUN();
