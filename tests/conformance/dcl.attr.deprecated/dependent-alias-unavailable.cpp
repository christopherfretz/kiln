// [dcl.attr.deprecated]/4, [temp.alias], [temp.res.dep] (WP-4849):
// dependent template-id naming an __attribute__((unavailable)) member alias
// template errors on use, is suppressed in an unavailable context, and acts as
// a substitution failure in SFINAE.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 13:19 error "'AT' is unavailable: un"
//@ diag: 11:27 note "'AT' has been explicitly marked unavailable here"

struct S {
  template<class U> using AT __attribute__((unavailable("un"))) = U;
};
template<class T> using Aat = typename T::template AT<int>;

__attribute__((unavailable)) Aat<S> ok_var;
__attribute__((unavailable)) void ok_fn() {
  Aat<S> x;
  (void)x;
}

template<class T, class = typename T::template AT<int>>
int sfinae_unavail(int) { return 1; }
template<class T>
int sfinae_unavail(long) { return 2; }
int res_unavail = sfinae_unavail<S>(0);

Aat<S> bad;
