#include "application.h"
#include "configloader.h"

int Application::Run() const
{
    return LoadConfig().empty() ? 1 : 0;
}
