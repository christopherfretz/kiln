#define S2(x) #x
void v(...);
#line 100 "unit.cpp"
struct Grown { char a[9]; Grown(); }; Grown::Grown() : a(__FILE__) {}
#line 100 "unit.cpp"
struct Same { char a[10]; Same(); }; Same::Same() : a(__FILE__) {}
#line 100 "unit.cpp"
struct Braced { char a[9]; Braced(); }; Braced::Braced() : a{__FILE__} {}
#line 100 "unit.cpp"
struct Named { char a[6]; Named(); }; Named::Named() : a(S2(alpha)) {}
#line 100 "unit.cpp"
struct Pointer { const char* p; Pointer(); }; Pointer::Pointer() : p(__FILE__) {}
#line 100 "unit.cpp"
struct Two { const char* p; char a[9]; Two(); }; Two::Two() : p(__FILE__), a(__FILE__) {}
#line 100 "unit.cpp"
struct Pair { char a[12]; }; void aggregate() { v(Pair{__FILE__}); }
#line 100 "unit.cpp"
void heap() { v(new char[12]{__FILE__}); }
#line 100 "unit.cpp"
void heap_grown() { v(new char[9]{__FILE__}); }
#line 100 "unit.cpp"
void literal() { v((char[12]){__FILE__}); }
#line 100 "unit.cpp"
void literal_grown() { v((char[9]){__FILE__}); }
#line 100 "unit.cpp"
void call() { v(__FILE__); }
#line 100 "unit.cpp"
void paren() { v(__extension__ (__extension__ (__FILE__))); }
#line 100 "unit.cpp"
void cast() { v((const char*)__FILE__, static_cast<const void*>(__FILE__)); }
#line 100 "unit.cpp"
char element() { return __FILE__[0]; }
#line 100 "unit.cpp"
void variable() { char a[] = __FILE__; v(a); }
#line 100 "unit.cpp"
void reference() { const auto& r = __FILE__; v(r); }
#line 100 "unit.cpp"
unsigned long size() { return sizeof(__FILE__); }
#line 100 "unit.cpp"
void chosen(bool b) { v(b ? __FILE__ : __FILE__); }
#line 100 "unit.cpp"
void stored() { static const char* const p = __FILE__; v(p); }
