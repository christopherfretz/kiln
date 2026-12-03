// [cpp.pragma]/1: '#pragma unused' is only accepted at translation-unit scope
// and at compound-statement item level; Clang rejects it in namespaces,
// linkage specifications, enum bodies, and non-compound sub-statements. WP-4162.
//@ expect: compile-fail
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 31:9 error "expected unqualified-id"
//@ diag: 35:9 error "expected unqualified-id"
//@ diag: 39:9 error "expected unqualified-id"
//@ diag: 45:9 error "expected unqualified-id"
//@ diag: 49:9 error "expected unqualified-id"
//@ diag: 53:9 error "expected unqualified-id"
//@ diag: 58:9 error "expected identifier"
//@ diag: 64:9 error "expected identifier"
//@ diag: 68:9 error "expected identifier"
//@ diag: 74:9 error "expected expression"
//@ diag: 77:9 error "expected expression"
//@ diag: 80:9 error "expected expression"
//@ diag: 83:9 error "expected expression"
//@ diag: 87:9 error "expected expression"
//@ diag: 90:9 error "expected expression"
//@ diag: 93:9 error "expected expression"
//@ diag: 98:9 error "expected expression"
//@ diag: 101:9 error "expected expression"
//@ diag: 105:9 error "expected expression"
int g = 0;
#pragma unused(g)

namespace N {
int nx = 0;
#pragma unused(nx)
}

namespace {
#pragma unused(g)
}

inline namespace IN {
#pragma unused(g)
int ny = 0;
}

extern "C" {
int ex = 0;
#pragma unused(ex)
}

extern "C"
#pragma unused(g)
void ext_fn();

__extension__
#pragma unused(g)
int after_ext = 0;

enum E {
    EA,
#pragma unused(EA)
    EB
};

enum class EC {
    ECA,
#pragma unused(ECA)
};

enum EFirst {
#pragma unused(g)
    EF0
};

void stmts(int x) {
    if (x)
#pragma unused(x)
        ;
    if (x) {} else
#pragma unused(x)
        ;
    while (0)
#pragma unused(x)
        ;
    for (; 0;)
#pragma unused(x)
        ;
    int arr[2] = {1, 2};
    for (int y : arr)
#pragma unused(y)
        ;
    do
#pragma unused(x)
    while (0);
    switch (x)
#pragma unused(x)
        ;
    switch (x) {
#pragma unused(x)
    case 0:
#pragma unused(x)
        break;
    default:
#pragma unused(x)
        break;
    }
L:
#pragma unused(x)
    ;
    (void)&&L;
}

void valid_contexts(int x) {
    if (x) {
#pragma unused(x)
    }
    try {
#pragma unused(x)
    } catch (...) {
#pragma unused(x)
    }
    auto lam = [](int p) {
#pragma unused(p)
    };
    (void)lam;
}
