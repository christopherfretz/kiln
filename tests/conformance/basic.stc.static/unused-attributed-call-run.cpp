// [basic.stc.static]/2 (WP-5909): a call is a side effect of an unused
// variable's initializer although another declaration of the function, in a
// block or in a template that is never instantiated, has the attribute
// `const` or `pure`.
//@ expect: run
//@ args: -Wno-unused-variable -Wno-vexing-parse
int n;
int in_template();
template <class T> void never() { int in_template() __attribute__((const)); }
static int a = in_template();
int in_template() { return ++n; }

int in_block();
void other() { int in_block() __attribute__((pure)); }
static int b = in_block();
int in_block() { return ++n; }

int main() { return n != 2; }
