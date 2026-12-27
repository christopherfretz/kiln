// [class.friend]/11, [namespace.udecl]: a friend declaration in a local
// class binds no name in the block, so a class that only such a declaration
// names does not conflict with the target of a `using_if_exists` that names
// nothing; nor does a namespace declared before it. Every program here is
// valid (WP-6501).
//@ expect: compile-ok
namespace d {}
#define IF_EXISTS __attribute__((using_if_exists))
int nested_block() {
  {
    struct F { friend struct a; };
    using d::a IF_EXISTS;
  }
  return 1;
}
int if_block(int t) {
  if (t) {
    struct F { friend class a; };
    using d::a IF_EXISTS;
  }
  return 1;
}
int lambda() {
  return [] {
    struct F { friend union a; };
    using d::a IF_EXISTS;
    return 1;
  }();
}
int generic_lambda() {
  return [](auto t) {
    struct F { friend struct a; };
    using d::a IF_EXISTS;
    return t;
  }(1);
}
template <class T> int lambda_in_template(T t) {
  return [=] {
    struct F { friend struct a; };
    using d::a IF_EXISTS;
    return t;
  }();
}
template <class T> int block_in_template(T) {
  {
    struct F { friend struct a; };
    using d::a IF_EXISTS;
  }
  return 1;
}
template <class T> int never_instantiated(T) {
  {
    struct F { friend struct a; };
    using d::a IF_EXISTS;
  }
  return 1;
}
int use() { return lambda_in_template(1) + block_in_template(1); }
namespace later {}
using d::later IF_EXISTS;
