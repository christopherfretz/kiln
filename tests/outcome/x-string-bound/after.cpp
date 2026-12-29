#define S2(x) #x
void v(...);
#line 100 "unit1.cpp"
struct Grown { char a[10]; Grown(); }; Grown::Grown() : a(__FILE__) {}
#line 100 "unit1.cpp"
struct Same { char a[10]; Same(); }; Same::Same() : a(__FILE__) {}
#line 100 "unit1.cpp"
struct Braced { char a[10]; Braced(); }; Braced::Braced() : a{__FILE__} {}
#line 100 "unit1.cpp"
struct Named { char a[7]; Named(); }; Named::Named() : a(S2(alpha)) {}
#line 100 "unit1.cpp"
struct Pointer { const char* p; Pointer(); }; Pointer::Pointer() : p(__FILE__) {}
#line 100 "unit1.cpp"
struct Two { const char* p; char a[10]; Two(); }; Two::Two() : p(__FILE__), a(__FILE__) {}
#line 100 "unit1.cpp"
struct Pair { char a[12]; }; void aggregate() { v(Pair{__FILE__}); }
#line 100 "unit1.cpp"
void heap() { v(new char[12]{__FILE__}); }
#line 100 "unit1.cpp"
void heap_grown() { v(new char[10]{__FILE__}); }
#line 100 "unit1.cpp"
void literal() { v((char[12]){__FILE__}); }
#line 100 "unit1.cpp"
void literal_grown() { v((char[10]){__FILE__}); }
#line 100 "unit1.cpp"
void call() { v(__FILE__); }
#line 100 "unit1.cpp"
void paren() { v(__extension__ (__extension__ (__FILE__))); }
#line 100 "unit1.cpp"
void cast() { v((const char*)__FILE__, static_cast<const void*>(__FILE__)); }
#line 100 "unit1.cpp"
char element() { return __FILE__[0]; }
#line 100 "unit1.cpp"
void variable() { char a[] = __FILE__; v(a); }
#line 100 "unit1.cpp"
void reference() { const auto& r = __FILE__; v(r); }
#line 100 "unit1.cpp"
unsigned long size() { return sizeof(__FILE__); }
#line 100 "unit1.cpp"
void chosen(bool b) { v(b ? __FILE__ : __FILE__); }
#line 100 "unit1.cpp"
void stored() { static const char* const p = __FILE__; v(p); }
