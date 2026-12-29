#define S2(x) #x
#define S(x) S2(x)
#define C2(a, b) a##b
#define C(a, b) C2(a, b)
#define ID(x) x
#define W(x) C(L, x)
#define WIDE_OPT2(...) #__VA_OPT__(L ## __VA_ARGS__)
#define WIDE_OPT(...) WIDE_OPT2(__VA_ARGS__)
#define UTF32_OPT2(...) #__VA_OPT__(U ## __VA_ARGS__)
#define UTF32_OPT(...) UTF32_OPT2(__VA_ARGS__)
#define OPT(...) #__VA_OPT__(__VA_ARGS__)
#define HERE __FILE__
#define TWICE(x) x x
#define AT "at " __FILE__
#define IN "in " __FILE__
#define PASS(f, ...) v(f, ## __VA_ARGS__)
void v(...);
unsigned long operator""_km(unsigned long long);
const char* operator""_s(const char*, unsigned long);
struct Member { unsigned char a[16]; Member(); };
#line 100 "unit.cpp"
const char* prefixed_line() { return S(C(L, __LINE__)); }
#line 100 "unit.cpp"
const char* line_or_prefixed() { return S(__LINE__); }
#line 100 "unit.cpp"
const char* prefixed_level() { return S(C(u8, __INCLUDE_LEVEL__)); }
#line 100 "unit.cpp"
const char* prefixed_in_va_opt() { return WIDE_OPT(__LINE__); }
#line 100 "unit.cpp"
const char* file_or_text() { return __FILE__; }
#line 100 "unit.cpp"
const char* once_or_twice() { return S(__LINE__); }
#line 100 "unit.cpp"
const char* text_or_wide_text() { return S(__FILE__); }
#line 100 "unit.cpp"
const char* one_file_or_two() { return __FILE__; }
#line 100 "unit.cpp"
const char* two_lines_or_one() { return S(__LINE__) S(__LINE__); }
#line 100 "unit.cpp"
auto other_prefix() { return W(__FILE__); }
#line 9 "unit.cpp"
const wchar_t* wide_line() { return W(S(__LINE__)); }
#line 100 "unit.cpp"
const wchar_t* prefixed_operand() { return C(L, S2(alpha)); }
#line 100 "unit.cpp"
const char8_t* prefixed_written() { return C(u8, "abc"); }
#line 100 "unit.cpp"
int pasted_digits() { return C(4, 2); }
#line 100 "unit.cpp"
int pasted_to_line() { return C(1, __LINE__); }
#line 9 "unit.cpp"
int pasted_and_moved() { return C(1, __LINE__); }
#line 9 "unit.cpp"
int line_to_line() { return C(__LINE__, __LINE__); }
#line 9 "unit.cpp"
int hexadecimal_line() { return C(0x, __LINE__); }
#line 100 "unit.cpp"
auto line_with_suffix() { return C(__LINE__, u); }
#line 9 "unit.cpp"
int pasted_name() { return C(__LI, NE__); }
#line 100 "unit.cpp"
int pasted_identifier() { int x100 = 1, y100 = 2; return C(x, __LINE__); }
#line 9 "unit.cpp"
unsigned long user_defined_number() { return C(__LINE__, _km); }
#line 100 "unit.cpp"
const char* user_defined_string() { return C(__FILE__, _s); }
#line 9 "unit.cpp"
const char* beside_and_moved() { return S(alpha __LINE__); }
#line 100 "unit.cpp"
const char* timestamp() { return S(alpha __TIMESTAMP__); }
#line 100 "unit.cpp"
const char* evaluation_method() { return S(alpha __FLT_EVAL_METHOD__); }
#line 100 "unit.cpp"
int pasted_evaluation_method() { return C(1, __FLT_EVAL_METHOD__); }
#line 100 "unit.cpp"
int evaluation_method_or_its_value() { return __FLT_EVAL_METHOD__; }
#line 100 "unit.cpp"
const char* through_an_argument() { return ID(__FILE__ ":" S(__LINE__)); }
#line 100 "unit.cpp"
const char* through_a_macro() { return HERE; }
#line 100 "unit.cpp"
const char* argument_twice() { return TWICE(__FILE__); }
#line 100 "unit.cpp"
const char* argument_twice_or_once() { return TWICE(__FILE__); }
#line 100 "unit.cpp"
const char* text_in_a_macro() { return AT ":" S(__LINE__); }
#line 100 "unit.cpp"
const char* raw_text() { return R"(at )" __FILE__; }
#line 100 "unit.cpp"
auto encoding() { return L"" __FILE__; }
#line 9 "unit.cpp"
const char* va_opt_line() { return OPT(__LINE__); }
#line 100 "unit.cpp"
const char* va_opt_operands() { return OPT(__LINE__, a); }
#line 9 "unit.cpp"
void last_comma() { PASS("x", __LINE__); }
#line 9 "unit.cpp"
unsigned long array_bound() { int a[__LINE__]; return sizeof a; }
#line 9 "unit.cpp"
int case_label(int v) { switch (v) { case __LINE__: return 1; } return 0; }
#line 100 "unit.cpp"
int feature_query() { return __has_builtin(__builtin_trap); }
#line 100 "a.cpp"
const char* line_directive() { return __FILE__; }
#line 100 "unit.cpp"
Member::Member() : a(__FILE__) {}
