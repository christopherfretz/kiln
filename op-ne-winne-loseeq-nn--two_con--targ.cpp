int hook(int) __attribute__((weak));
namespace N { struct K {}; template <class U> struct B {}; struct D : B<int> {}; }
using N::K; using N::B; using N::D;
template <class T> struct Set { friend int hook(int) { return 1; } using type = K; };
template <class X, class Y> struct Id { using t = Y; };
template <class T> concept C1 = sizeof(T) > 0;
int who;
B<int> b; const B<int> cb{}; D d; const D cd{}; short sh; int in; const int cin_ = 1; int arr[3]; int fn(int) { return 0; }
int nfn(int) noexcept { return 0; } enum E1 { e1 }; enum class E2 { x }; E1 ev; E2 fv; struct BF { int bits : 5; } bf;
template <class U> struct LT {
friend bool operator!=(LT&, B<int>) requires (sizeof(U) > 0) { who = 1; return false; }
friend bool operator!=(LT&, B<int>) { who = 3; return false; }

};
using L = LT<int>;

template <class T, class = typename Set<T>::type> bool operator==(L&, B<T>) { who = 2; return bool(); }
L l;
int main() { (void)(l != b); return who * 60 + (&hook != nullptr ? 50 : 7); }
