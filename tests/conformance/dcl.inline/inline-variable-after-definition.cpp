// [dcl.inline]/6 (WP-4559) prohibits a first inline declaration after a definition.
//@ expect: compile-fail
//@ std: c++17
//@ strict-diags
//@ diag: 29:19 error "inline declaration of 'initialized' follows non-inline definition"
//@ diag: 28:5 note "previous definition is here"
//@ diag: 35:19 error "inline declaration of 'prior_definition' follows non-inline definition"
//@ diag: 33:5 note "previous definition is here"
//@ diag: 38:19 error "inline declaration of 'no_initializer' follows non-inline definition"
//@ diag: 37:5 note "previous definition is here"
//@ diag: 41:12 error "inline declaration of 'second_definition' follows non-inline definition"
//@ diag: 40:5 note "previous definition is here"
//@ diag: 41:12 error "redefinition of 'second_definition'"
//@ diag: 40:5 note "previous definition is here"
//@ diag: 44:32 error "inline declaration of 'thread_storage' follows non-inline definition"
//@ diag: 43:5 note "previous definition is here"
//@ diag: 44:32 error "thread-local declaration of 'thread_storage' follows non-thread-local declaration"
//@ diag: 43:5 note "previous definition is here"
//@ diag: 47:22 error "inline declaration of 'member' follows non-inline definition"
//@ diag: 46:40 note "previous definition is here"
//@ diag: 50:37 error "inline declaration of 'primary' follows non-inline definition"
//@ diag: 49:23 note "previous definition is here"
//@ diag: 54:26 error "inline declaration of 'value' follows non-inline definition"
//@ diag: 53:19 note "previous definition is here"
//@ diag: 54:26 error "redefinition of 'value'"
//@ diag: 53:19 note "previous definition is here"

int initialized = 1;
inline extern int initialized;
extern int initialized;
inline extern int initialized;

int prior_definition = 2;
extern int prior_definition;
inline extern int prior_definition;

int no_initializer;
inline extern int no_initializer;

int second_definition = 3;
inline int second_definition = 4;

int thread_storage = 5;
thread_local inline extern int thread_storage;

namespace N { inline namespace I { int member = 6; } }
inline extern int N::member;

template<class T> int primary = 7;
template<class T> inline extern int primary;

struct StaticMember { static int value; };
int StaticMember::value = 8;
inline int StaticMember::value;
