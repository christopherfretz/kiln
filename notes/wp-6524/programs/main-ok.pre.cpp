// list old neu h mv::h
// main says Ok. The moved using-declaration names { old::h(int) } before the edit and
// { neu::h(int), neu::h(long) } after it. mv::h(1L): 1 before, 7 after; both programs compile without a message.
namespace old { inline int h(int) { return 1; } }
namespace neu { inline int h(long) { return 7; } }
namespace old { namespace mv { using ::old::h; } }
int main() { return old::mv::h(1L); }
