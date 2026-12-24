// A trivial default constructor, but the destructor is constexpr only by a
// definition after the variables: their destruction is still judged at the
// declaration, so all but the last one are registered.
struct D {
  constexpr ~D();
  int v;
};
struct Holder {
  int n;
  D d[2];
};
D plain;
static D internal;
inline D inl;
thread_local D tls;
D array[2];
Holder holder;
struct S {
  static D member;
};
D S::member;
D &local() {
  static D l;
  return l;
}
constexpr D::~D() {}
D after;
int main() { return plain.v + internal.v + inl.v + tls.v + array[1].v + holder.n + S::member.v + local().v + after.v + 4; }
