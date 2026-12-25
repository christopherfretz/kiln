// list old neu h mv::h
namespace neu { constexpr int h(int) { return 1; } }
namespace neu { namespace mv { using ::neu::h; } }
namespace old { constexpr int h(long) { return 7; } }
namespace old { namespace mv { using ::neu::h; } }
