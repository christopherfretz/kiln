// Companion destructor `type` rows carry an explicit typed link (`dtor-of=`)
// to their primary `member`/`expr` destructor row for both qualified and
// unqualified destructor calls, while genuine scalar pseudo-destructors carry
// no companion link (spec/ast.md §18.4, WP-4721).
//@ std: c++17
//@ written-refs: destructor-companion-links.refs

namespace legacy::detail {
struct Item {
  ~Item() {}
  void destroy_self() { Item::~Item(); }
};
} // namespace legacy::detail

namespace legacy {
struct Wrapper {
  detail::Item member;
  void destroy() { member.detail::Item::~Item(); }
};
} // namespace legacy

namespace fwd_ns {
class Buf;
template <class T>
T as();
class Buf {
public:
  ~Buf() {}
};
void destroy_unqual() { as<Buf>().~Buf(); }
} // namespace fwd_ns

namespace alias_ns {
using ItemAlias = legacy::detail::Item;
}

using LocalAlias = legacy::detail::Item;

namespace scalar_ns {
using ScalarAlias = int;
}

using LocalScalar = int;

void exercise(legacy::detail::Item *p, int *ip) {
  using legacy::detail::Item;
  p->Item::~Item();
  p->~Item();
  p->LocalAlias::~LocalAlias();
  p->alias_ns::ItemAlias::~ItemAlias();
  ip->~LocalScalar();
  ip->scalar_ns::ScalarAlias::~ScalarAlias();
}

int main() { legacy::Wrapper w; }
