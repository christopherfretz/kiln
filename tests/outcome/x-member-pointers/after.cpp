namespace std { class type_info { public: virtual ~type_info(); }; }
struct A { int x; int y; virtual void f(); void g(); };
struct B : A { void h(); };
int A::* data() { return &A::y; }
void (A::*function())() { return &A::g; }
void (B::*derived())() { return &B::h; }
int apply(A& a, int A::* p) { return a.*p; }
const std::type_info& of() { return typeid(B); }
B* cast(A* a) { return static_cast<B*>(a); }
void qualified(B& b) { b.f(); }
