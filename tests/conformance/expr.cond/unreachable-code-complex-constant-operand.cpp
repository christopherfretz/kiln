// GNU `x ?: y` with a constant complex prvalue `x`: the second operand is
// never evaluated.
//@ args: -Wunreachable-code-aggressive
//@ strict-diags
//@ diag: 6:62 warning "code will never be executed"
_Complex int k(_Complex int y) { return (_Complex int){5} ?: y; }
