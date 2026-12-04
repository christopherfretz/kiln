// WP-4235: qualified routes for redeclared variable template-ids (plain and
// inline namespaces) and written-reference rows on `friend struct` naming
// existing classes (`friend struct FC;`, `friend struct ns::FC;`,
// `friend struct L::InlineFC;`).
//@ written-refs: redecl-var-template-and-friend-routes.refs
//@ std: c++20

namespace ns {
  template <class T> extern T tv;
  struct FC;
}
template <class T> T ns::tv = T(1);

namespace L {
  inline namespace v1 {
    template <class T> extern T itv;
    struct InlineFC;
  }
}
template <class T> T L::itv = T(2);

namespace ns {
  struct Host {
    friend struct FC;
    friend struct ns::FC;
    friend struct L::InlineFC;
  };
}

int use_all() {
  return ns::tv<int> + L::itv<int>;
}
