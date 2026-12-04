// Namespace-scope anonymous-union members record transparent anonymous-record
// route steps for both qualified and unqualified lookup (WP-4290), including
// nested anonymous structs/unions, unnamed namespaces, inline namespaces, and
// using-directives. Class-scope and block-scope anonymous unions stay out of
// namespace route scope.
//@ written-refs: anon-union-routes.refs
namespace legacy {
static union { int au; };
inline int ua() { return au; }
}
int f() { return legacy::au; }

namespace nested_ns {
static union {
  struct {
    int s_mem;
    union { int deep; };
  };
};
inline int use_unqual() { return s_mem + deep; }
}
int use_nested_qual() { return nested_ns::s_mem + nested_ns::deep; }

namespace {
union {
  int anon_mem;
  struct { int anon_nested; };
};
int use_in_anon() { return anon_mem + anon_nested; }
}
int use_from_global() {
  return anon_mem + ::anon_mem + anon_nested + ::anon_nested;
}

namespace versioned {
inline namespace v1 {
static union { int v_mem; };
}
inline int use_inline() { return v_mem; }
}
namespace via { using namespace versioned; }
int use_via() { return versioned::v_mem + via::v_mem; }
int use_block_udir() { using namespace versioned; return v_mem; }

static union { int global_mem; };
int use_global() { return global_mem + ::global_mem; }

struct ClassHolder {
  union {
    int cls_au;
    struct { int cls_nested; };
  };
  int use_member() { return cls_au + cls_nested + ClassHolder::cls_au; }
};
int use_class_member(ClassHolder c) { return c.cls_au + c.cls_nested; }
int ClassHolder::*mem_ptr = &ClassHolder::cls_au;

int use_block_anon() {
  union { int local_au; };
  return local_au;
}

int use_block_using() {
  using legacy::au;
  return au;
}
