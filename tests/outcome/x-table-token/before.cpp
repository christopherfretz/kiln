#define S2(x) #x
#define S(x) S2(x)
#define C2(a, b) a##b
#define C(a, b) C2(a, b)
#define ID(x) x
#define W2(x) L##x
#define W(x) W2(x)
void v(...);
#line 9 "unit.cpp"
const char* text() { return S(__LINE__); }
#line 9 "unit.cpp"
const char* text_twice() { return S(S(__LINE__)); }
#line 100 "unit.cpp"
const char* beside() { return S(alpha __LINE__); }
#line 100 "unit.cpp"
const char* after() { return S(__LINE__ alpha); }
#line 100 "unit.cpp"
const char* two() { return S(__LINE__ __LINE__); }
#line 100 "unit.cpp"
const char* with_counter() { return S(__LINE__ __COUNTER__); }
#line 100 "unit.cpp"
const char* with_clock() { return S(__FILE__ __DATE__); }
#line 100 "unit.cpp"
const char* nested_clock() { return S(S(alpha) S(__FILE__ __DATE__)); }
#line 100 "unit.cpp"
int pasted() { return C(1, __LINE__); }
#line 100 "unit.cpp"
int pasted_counter() { return C(__LINE__, __COUNTER__); }
#line 9 "unit.cpp"
int pasted_alone() { return C(, __LINE__); }
#line 100 "unit.cpp"
const wchar_t* wide() { return W(__FILE__); }
#line 100 "unit.cpp"
const wchar_t* wide_text() { return W(S(alpha __LINE__)); }
