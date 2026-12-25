// list old neu h mv::h
namespace neu { constexpr int h(int) { return 1; } }
namespace old { inline namespace v1 { constexpr int h(long) { return 7; } } }
namespace neu { namespace mv { using ::neu::h; } }
namespace neu { namespace mv { using ::neu::h; } }
