namespace n { struct L; void h(L); }
namespace n {
struct S { void* p = (void*)&h; };
void g() { S s; }
} namespace n {
struct L { int a; };
}
int k() { n::L l{}; return l.a; }
