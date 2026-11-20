execute_process(COMMAND "${NM}" -g "${LIBRARY}"
  RESULT_VARIABLE result OUTPUT_VARIABLE symbols ERROR_VARIABLE error)
if(NOT result EQUAL 0)
  message(FATAL_ERROR "nm failed: ${error}")
endif()

foreach(symbol
    CLU_RT_init
    CLU_RT_array_create CLU_RT_array_addh)
  # Mach-O prefixes C symbols with one underscore; ELF does not.
  if(NOT symbols MATCHES "[ \t]T[ \t]+_?${symbol}(\r?\n|$)")
    message(FATAL_ERROR "Missing unmangled C definition: ${symbol}")
  endif()
endforeach()
