// list old neu h mv::h
namespace neu { inline int h(int) { return 1; } }
namespace old { inline namespace v1 { inline int h(long) { return 7; } } }
namespace neu { namespace mv { using ::neu::h; } }
int main() { return neu::mv::h(1L); }
