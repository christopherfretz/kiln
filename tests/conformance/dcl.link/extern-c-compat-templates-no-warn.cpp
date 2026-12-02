// [dcl.link], -Wextern-c-compat (WP-3958): local classes inside generic or
// explicitly-templated lambdas, function templates, and class template member
// functions inside `extern "C"` (and template instantiations / explicit
// instantiations) do not trigger -Wextern-c-compat, matching clang.
//@ expect: compile-ok
//@ args: -std=c++20 -Wall -Wextra -Werror
//@ strict-diags

template <class T>
void tmpl_fn(T) {
  struct LocalInTmplFn {};
  union UnionInTmplFn {};
  (void)sizeof(LocalInTmplFn);
  (void)sizeof(UnionInTmplFn);
}

template <class T>
struct TmplClass {
  struct NestedEmpty {};
  void method() {
    struct LocalInMethod {};
    (void)sizeof(LocalInMethod);
  }
  template <class U>
  void member_tmpl(U) {
    struct LocalInMemberTmpl {};
    (void)sizeof(LocalInMemberTmpl);
  }
};

template <class T>
void exp_fn(T) {}

template <class T>
struct ExpStruct {};

template <class T>
int exp_var = 0;

extern "C" void f_generic_lambda(void) {
  auto l = [](auto x) {
    struct Tag {};
    (void)x;
    (void)sizeof(Tag);
    return 0;
  };
  l(1);
}

extern "C" void g_explicit_tparam_lambda(void) {
  auto l = []<class T>() {
    union U {};
    (void)sizeof(U);
    return 0;
  };
  l.operator()<int>();
}

extern "C" void h_nested_lambda_in_generic(void) {
  auto l = [](auto) {
    auto inner = []() {
      struct NestedTag {};
      (void)sizeof(NestedTag);
      return 0;
    };
    return inner();
  };
  l(1);
}

extern "C" void i_call_templates(void) {
  tmpl_fn(1);
  TmplClass<int> c;
  TmplClass<int>::NestedEmpty ne;
  (void)ne;
  c.method();
  c.member_tmpl(1);
}

extern "C" {
  template void exp_fn<double>(double);
  template struct ExpStruct<double>;
  template int exp_var<double>;

  extern "C++" {
    template <> struct ExpStruct<int> {};
    template <class T> struct ExpStruct<T*> {};
  }
}

extern "C" template void exp_fn<float>(float);
extern "C" template struct ExpStruct<float>;
extern "C" template int exp_var<float>;
