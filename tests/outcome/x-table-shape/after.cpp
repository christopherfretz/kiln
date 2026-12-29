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
struct Member { signed char a[16]; Member(); };
#line 100 "unit.cpp"
const char* prefixed_line() { return S(C(U, __LINE__)); }
#line 100 "unit.cpp"
const char* line_or_prefixed() { return S(C(L, __LINE__)); }
#line 100 "unit.cpp"
const char* prefixed_level() { return S(C(u, __INCLUDE_LEVEL__)); }
#line 100 "unit.cpp"
const char* prefixed_in_va_opt() { return UTF32_OPT(__LINE__); }
#line 100 "unit.cpp"
const char* file_or_text() { return S(__FILE__); }
#line 100 "unit.cpp"
const char* once_or_twice() { return S(S(__LINE__)); }
#line 100 "unit.cpp"
const char* text_or_wide_text() { return S(W(__FILE__)); }
#line 100 "unit.cpp"
const char* one_file_or_two() { return __FILE__ __FILE__; }
#line 100 "unit.cpp"
const char* two_lines_or_one() { return S(__LINE__); }
#line 100 "unit.cpp"
auto other_prefix() { return C(u, __FILE__); }
#line 100 "unit.cpp"
const wchar_t* wide_line() { return W(S(__LINE__)); }
#line 100 "unit.cpp"
const wchar_t* prefixed_operand() { return C(L, S2(beta)); }
#line 100 "unit.cpp"
const char8_t* prefixed_written() { return C(u8, "abd"); }
#line 100 "unit.cpp"
int pasted_digits() { return C(4, 3); }
#line 100 "unit.cpp"
int pasted_to_line() { return C(2, __LINE__); }
#line 100 "unit.cpp"
int pasted_and_moved() { return C(1, __LINE__); }
#line 100 "unit.cpp"
int line_to_line() { return C(__LINE__, __LINE__); }
#line 100 "unit.cpp"
int hexadecimal_line() { return C(0x, __LINE__); }
#line 100 "unit.cpp"
auto line_with_suffix() { return C(__LINE__, ul); }
#line 100 "unit.cpp"
int pasted_name() { return C(__LI, NE__); }
#line 100 "unit.cpp"
int pasted_identifier() { int x100 = 1, y100 = 2; return C(y, __LINE__); }
#line 100 "unit.cpp"
unsigned long user_defined_number() { return C(__LINE__, _km); }
#line 100 "other.cpp"
const char* user_defined_string() { return C(__FILE__, _s); }
#line 100 "unit.cpp"
const char* beside_and_moved() { return S(alpha __LINE__); }
#line 100 "unit.cpp"
const char* timestamp() { return S(beta __TIMESTAMP__); }
#line 100 "unit.cpp"
const char* evaluation_method() { return S(beta __FLT_EVAL_METHOD__); }
#line 100 "unit.cpp"
int pasted_evaluation_method() { return C(2, __FLT_EVAL_METHOD__); }
#line 100 "unit.cpp"
int evaluation_method_or_its_value() { return 0; }
#line 100 "unit.cpp"
const char* through_an_argument() { return __FILE__ ":" S(__LINE__); }
#line 100 "unit.cpp"
const char* through_a_macro() { return ID(ID(__FILE__)); }
#line 100 "unit.cpp"
const char* argument_twice() { return __FILE__ __FILE__; }
#line 100 "unit.cpp"
const char* argument_twice_or_once() { return __FILE__; }
#line 100 "unit.cpp"
const char* text_in_a_macro() { return IN ":" S(__LINE__); }
#line 100 "unit.cpp"
const char* raw_text() { return R"(in )" __FILE__; }
#line 100 "unit.cpp"
auto encoding() { return u"" __FILE__; }
#line 100 "unit.cpp"
const char* va_opt_line() { return OPT(__LINE__); }
#line 100 "unit.cpp"
const char* va_opt_operands() { return OPT(__LINE__, b); }
#line 100 "unit.cpp"
void last_comma() { PASS("x", __LINE__); }
#line 100 "unit.cpp"
unsigned long array_bound() { int a[__LINE__]; return sizeof a; }
#line 100 "unit.cpp"
int case_label(int v) { switch (v) { case __LINE__: return 1; } return 0; }
#line 100 "unit.cpp"
int feature_query() { return __has_builtin(no_such_builtin); }
#line 100 "b.cpp"
const char* line_directive() { return __FILE__; }
#line 100 "unit.cpp"
Member::Member() : a(__FILE__) {}
