// [temp.inst]/5: a tag can stay incomplete. Only the last two members
// are needed for constant evaluation after their first ordinary uses.
struct Tag;
template<class T, class G> struct Strong {
  T value;
  [[gnu::noinline]] constexpr T get() const { return value + 1; }
  constexpr T checked() const { return value + 2; }
  constexpr T initial() const { return value + 3; }
};
using Number = Strong<int, Tag>;
int read(Number n) { return n.get() + n.get(); }
int check(Number n) { return n.checked(); }
int init(Number n) { return n.initial(); }
static_assert(Number{10}.checked() == 12);
int stored = Number{20}.initial();
