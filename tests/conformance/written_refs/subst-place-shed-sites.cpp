// spec/ast.md §18.14.12 "Places of the other key kinds" (WP-4981): a site
// that makes an on-demand token-less row only for attempts sheds keys of
// other kinds. When a decl-init, return-init or lambda-capture site's
// attempts are only Satisfaction keys, no `decl-init`, `return-init` or
// `lambda-capture` row is made and the keys are marked `unswept:hook`.
// (`W<int>`'s copy constructor key is also refused `unswept:spec-replay`
// when `W<int>` is instantiated; the lower tag wins.
// The lambda-capture site is the closure's copy, `auto m = l`: the
// init-capture's prvalue makes no capture row.)
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: subst-place-shed-sites.refs

struct A {};

template <class T> concept sized = sizeof(T) >= 1;
template <class T> concept on_decl = sized<T>;
void decl_init() {
  on_decl auto x = A{};
  (void)x;
}

template <class T> concept bounded = sizeof(T) <= 64;
template <class T> concept on_return = bounded<T>;
on_return auto return_init() { return A{}; }

template <class T> concept small = sizeof(T) <= 8;
template <class T> struct W {
  W() = default;
  W(const W &) requires small<T> = default;
};
int lambda_capture() {
  auto l = [w = W<int>{}] { return 1; };
  auto m = l;
  return m();
}
