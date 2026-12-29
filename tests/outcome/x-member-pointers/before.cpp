namespace std { class type_info { public: virtual ~type_info(); }; }
struct A { int x; int y; virtual void f(); void g(); };
struct B : A { void h(); };
int A::* data() { return &A::x; }
void (A::*function())() { return &A::f; }
void (B::*derived())() { return &A::g; }
int apply(A& a, int A::* p) { return a.*p; }
const std::type_info& of() { return typeid(A); }
B* cast(A* a) { return dynamic_cast<B*>(a); }
void qualified(B& b) { b.A::f(); }
