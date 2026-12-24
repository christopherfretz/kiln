// sizeof(S[3]) must be 24. The array type was used while S was incomplete.
extern "C" int printf(const char *, ...);
struct S;
using P = S (*)[3];
constexpr P p = nullptr;
template <P x> struct Q {};
Q<p> q;
struct S { int a, b; };
S arr[3];
template <class T> int tsize() { return sizeof(T); }
int main() {
  S(*r)[3] = &arr;
  printf("%d %d %d %d %d\n", (int)sizeof(S[3]), (int)sizeof(arr), (int)tsize<S[3]>(), (int)((char *)(r + 1) - (char *)r), (int)sizeof(S[2][3]));
}
