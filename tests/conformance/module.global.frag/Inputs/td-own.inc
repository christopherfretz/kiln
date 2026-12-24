// Included with TYPE, VALUE, NAME and PICK defined by the including file.
template <class T> concept One = sizeof(T) == 1;
template <class T> concept Four = sizeof(T) == 4;

static int helper(TYPE) { return sizeof(TYPE) == 1 ? 1 : 2; }
static int calls_helper() { return helper(0) * 10 + VALUE; }

inline int NAME() { return VALUE; }

template <class T>
  requires PICK<T>
inline int pick(T) { return VALUE; }

inline int width(TYPE) { return sizeof(TYPE); }

static int counter = VALUE;
namespace {
struct Local {
  TYPE member;
};
enum Kind { kind = VALUE };
}
static int calls_local() { return sizeof(Local) * 10 + kind; }
namespace td {
static int inner() { return VALUE; }
static int calls_inner() { return inner() + counter; }
}
