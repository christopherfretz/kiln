// The initializer reads an element of a `const int` array: no constant
// expression, but a fold reads it (WP-5683). With `-DREJECT=n` a `constinit`
// variable of that kind, which is an error.
extern "C" int printf(const char *, ...);
const int a[2] = {4, 5};
struct S {
  int x;
  constexpr S(const int *p) : x(p[1]) {}
  constexpr S(int v, int) : x(v) {}
};
struct T { int x; };
struct Member { S s; int k; constexpr Member(const int *p) : s(p), k(1) {} };
struct ListMember { S s; int k; };
struct Base : S { constexpr Base(const int *p) : S(p) {} };

S o_copy_call = S(a);
S o_call(a);
S o_brace{a};
S o_convert = a;
S o_copy_brace = S{a};
extern const S o_const;
const S o_const = S(a);
S o_value = S(a[1], 0);
T o_aggregate = T{a[1]};
S o_array[2] = {S(a), a};
S o_array_brace[2]{{a}, {a[1], 0}};
Member o_member(a);
ListMember o_list_member{a, 1};
Base o_base(a);
struct Static { static S o_static_member; };
S Static::o_static_member(a);
template <class V> V o_template(a);
S o_function() { static S o_local(a); return o_local; }
thread_local S o_thread(a);

#if REJECT == 1
constinit S rejected = S(a);
#elif REJECT == 2
constinit S rejected(a[1], 0);
#elif REJECT == 3
constinit T rejected = T{a[1]};
#elif REJECT == 4
constinit S rejected[2] = {a, a};
#elif REJECT == 5
constinit Member rejected(a);
#elif REJECT == 6
constinit Base rejected(a);
#endif

int main() {
  const int all[] = {o_copy_call.x, o_call.x, o_brace.x, o_convert.x, o_copy_brace.x, o_const.x, o_value.x,
    o_aggregate.x, o_array[0].x, o_array[1].x, o_array_brace[0].x, o_array_brace[1].x, o_member.s.x,
    o_list_member.s.x, o_base.x, Static::o_static_member.x, o_template<S>.x, o_function().x, o_thread.x};
  for (int i : all) printf("%d ", i);
  printf("\n");
}
