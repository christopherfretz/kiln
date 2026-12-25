// list old neu h mv::h
// main says Ok. The target neu::h(int) is NOT listed; old::h(long) is and lands beside it. mv::h(1L): 1 before, 7 after.
namespace neu { inline int h(int) { return 1; } }
namespace old { inline int h(long) { return 7; } }
namespace old { namespace mv { using ::neu::h; } }
int main() { return old::mv::h(1L); }
