// [cpp.line] (WP-3893): live `#line` directives and GNU line markers are
// recorded in `line_directives()` with `ReadOwner::Line` macro reads for
// expanded operands; skipped conditional groups produce no rows.
//@ expect: compile-ok
//@ strict-diags
//@ pp-record: line-directives.record
#define L 42
#define F "virt.cpp"
#line L F
# 77 "gnu.cpp"
#if 0
#line 99 "dead.cpp"
#endif
#line 10
int ok = 1;
