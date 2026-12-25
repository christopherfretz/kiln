// list old neu h mv::h
// main says Ok. The declaration names two functions, old::h(int) and old::v1::h(long); only the first is listed.
// No text names both afterwards. mv::h(1L): 7 before, 1 after (written ::neu::h).
namespace old { inline int h(int) { return 1; } inline namespace v1 { inline int h(long) { return 7; } } }
namespace old { namespace mv { using ::old::h; } }
int main() { return old::mv::h(1L); }
