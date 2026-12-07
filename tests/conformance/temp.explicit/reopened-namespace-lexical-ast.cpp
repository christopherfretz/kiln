// [temp.explicit]/2, [namespace.def] (spec/ast.md §4.1, WP-4738):
// an explicit instantiation definition in a reopened namespace following an
// `extern template` in an earlier opening creates a redeclaration in the
// reopened namespace opening (matching clang 19 and 22 `-ast-dump`), leaving
// the `extern template` in its own earlier opening.
//@ expect: ast
//@ std: c++20
//@ skip(clang): clang-ast compares ClassTemplateSpecializationDecl ids via the primary template's list (verified against clang 19 and 22 `-ast-dump`)
namespace legacy {
  namespace cl {
    int before() { return 0; }
    template<class T> struct Box { T value; };
    extern template class Box<int>;
    int after() { return 0; }
    int sibling() { return 0; }
  }
  int unrelated() { return 0; }
}
namespace legacy { namespace cl { template class Box<int>; } }
int main() { return legacy::cl::Box<int>{legacy::unrelated()}.value; }
