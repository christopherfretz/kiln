//@ expect: compile-ok
//@ args: -fconstexpr-memory=4294967296 -fconstexpr-steps=67108864
//@ mem<=256
// Both the real allocation and the fake-hog allocation exceed the Linux
// budget plus the adaptive stack allowance. xtask must report KILLED.
// fake-hog-mib: 480

consteval bool allocate() {
    auto *p = new long[60000000];
    p[59999999] = 1;
    bool ok = p[59999999] == 1;
    delete[] p;
    return ok;
}

static_assert(allocate());
