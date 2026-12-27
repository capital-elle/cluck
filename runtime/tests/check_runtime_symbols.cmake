execute_process(COMMAND "${NM}" -g "${LIBRARY}"
  RESULT_VARIABLE result OUTPUT_VARIABLE symbols ERROR_VARIABLE error)
if(NOT result EQUAL 0)
  message(FATAL_ERROR "nm failed: ${error}")
endif()

foreach(symbol
    CLU_RT_init_v1 CLU_RT_finish CLU_RT_uncaught_failure CLU_RT_bad_status
    CLU_RT_array_create CLU_RT_array_new CLU_RT_array_predict CLU_RT_array_fill
    CLU_RT_array_constructor_addh CLU_RT_array_fetch CLU_RT_array_store CLU_RT_array_bottom
    CLU_RT_array_top CLU_RT_array_addh CLU_RT_array_addl CLU_RT_array_remh CLU_RT_array_reml
    CLU_RT_array_set_low CLU_RT_array_trim
    CLU_RT_array_low CLU_RT_array_high CLU_RT_array_size CLU_RT_array_empty
    CLU_RT_int_parse CLU_RT_int_unparse
    CLU_RT_int_from_to CLU_RT_int_from_to_by CLU_RT_string_chars
    CLU_RT_array_elements CLU_RT_array_indexes CLU_RT_sequence_elements CLU_RT_sequence_indexes
    CLU_RT_real_parse CLU_RT_real_unparse CLU_RT_real_exponent CLU_RT_real_mantissa
    CLU_RT_e_form CLU_RT_f_form CLU_RT_g_form
    CLU_RT_fields_compare CLU_RT_fields_copy CLU_RT_tagged_compare
    CLU_RT_tagged_copy CLU_RT_fields_get CLU_RT_fields_set
    CLU_RT_shallow_copy CLU_RT_fields_replace CLU_RT_tagged_change
    CLU_RT_tagged_make CLU_RT_tagged_is CLU_RT_tagged_value
    CLU_RT_record_constructor_new CLU_RT_struct_constructor_new
    CLU_RT_find_instance CLU_RT_instance_block
    CLU_RT_box_any CLU_RT_force CLU_RT_force_entry
    CLU_RT_array_copy1 CLU_RT_collection_compare CLU_RT_collection_copy
    CLU_RT_array_fill_copy CLU_RT_sequence_fill_copy
    CLU_RT_sequence_new CLU_RT_sequence_constructor_addh CLU_RT_sequence_fill CLU_RT_sequence_e2s
    CLU_RT_sequence_size CLU_RT_sequence_empty CLU_RT_sequence_fetch CLU_RT_sequence_bottom
    CLU_RT_sequence_top CLU_RT_sequence_replace
    CLU_RT_sequence_addh CLU_RT_sequence_addl CLU_RT_sequence_remh CLU_RT_sequence_reml
    CLU_RT_sequence_concat CLU_RT_sequence_subseq CLU_RT_sequence_a2s CLU_RT_sequence_s2a
    CLU_RT_now CLU_RT_now_utc CLU_RT_date_create
    CLU_RT_date_create_with_tz CLU_RT_date_convert_to_tz CLU_RT_date_get_all
    CLU_RT_date_create_with_fold CLU_RT_date_get_all_with_fold
    CLU_RT_date_is_ambiguous CLU_RT_date_get_fold CLU_RT_date_earlier CLU_RT_date_later
    CLU_RT_date_get_all_with_tz CLU_RT_date_get_day CLU_RT_date_get_month
    CLU_RT_date_get_year CLU_RT_date_get_hour CLU_RT_date_get_minute
    CLU_RT_date_get_second CLU_RT_date_get_tz CLU_RT_date_get_utc_offset
    CLU_RT_date_unparse CLU_RT_date_unparse_date CLU_RT_date_unparse_time
    CLU_RT_date_copy CLU_RT_date_to_utc CLU_RT_date_lt
    CLU_RT_date_le CLU_RT_date_gt CLU_RT_date_ge
    CLU_RT_date_equal CLU_RT_date_same_instant
    CLU_RT_file_name_create CLU_RT_file_name_parse CLU_RT_file_name_unparse
    CLU_RT_file_name_get_dir CLU_RT_file_name_get_name CLU_RT_file_name_get_suffix
    CLU_RT_file_name_get_other CLU_RT_file_name_make_output CLU_RT_file_name_make_temp
    CLU_RT_file_name_equal CLU_RT_file_name_copy
    CLU_RT_working_dir CLU_RT_set_working_dir CLU_RT_delete_file CLU_RT_rename_file CLU_RT_user_name
    CLU_RT_istream_open CLU_RT_istream_get_name CLU_RT_istream_empty CLU_RT_istream_reset
    CLU_RT_null_encode CLU_RT_null_decode CLU_RT_bool_encode CLU_RT_bool_decode
    CLU_RT_int_encode CLU_RT_int_decode CLU_RT_real_encode CLU_RT_real_decode
    CLU_RT_char_encode CLU_RT_char_decode CLU_RT_string_encode CLU_RT_string_decode
    CLU_RT_date_encode CLU_RT_date_decode CLU_RT_file_name_encode CLU_RT_file_name_decode
    CLU_RT_unsupported_encode CLU_RT_unsupported_decode CLU_RT_image_encode CLU_RT_image_decode
    CLU_RT_stream_open CLU_RT_stream_get_name
    CLU_RT_stream_get_date CLU_RT_stream_set_date
    CLU_RT_stream_primary_input CLU_RT_stream_primary_output CLU_RT_stream_error_output
    CLU_RT_stream_can_read CLU_RT_stream_can_write CLU_RT_stream_is_closed
    CLU_RT_stream_getc CLU_RT_stream_peekc CLU_RT_stream_empty CLU_RT_stream_getl
    CLU_RT_stream_getc_image CLU_RT_stream_getbuf CLU_RT_stream_get_prompt CLU_RT_stream_set_prompt
    CLU_RT_stream_get_input_buffered CLU_RT_stream_set_input_buffered
    CLU_RT_stream_get_output_buffered CLU_RT_stream_set_output_buffered
    CLU_RT_stream_gets CLU_RT_stream_is_terminal CLU_RT_stream_putc
    CLU_RT_stream_putc_image CLU_RT_stream_puts CLU_RT_stream_putl
    CLU_RT_stream_putzero CLU_RT_stream_putleft CLU_RT_stream_putright CLU_RT_stream_putspace
    CLU_RT_stream_get_lineno CLU_RT_stream_set_lineno
    CLU_RT_stream_get_line_length CLU_RT_stream_get_page_length
    CLU_RT_stream_reset CLU_RT_stream_flush CLU_RT_stream_close
    CLU_RT_string_size CLU_RT_string_empty CLU_RT_string_fetch
    CLU_RT_string_indexc CLU_RT_string_indexs
    CLU_RT_string_lt CLU_RT_string_le CLU_RT_string_ge CLU_RT_string_gt
    CLU_RT_string_equal CLU_RT_string_copy
    CLU_RT_string_c2s CLU_RT_string_concat CLU_RT_string_append
    CLU_RT_string_rest CLU_RT_string_substr
    CLU_RT_string_s2ac CLU_RT_string_ac2s
    clu_fail clu_panic clu_string_size clu_string_bytes clu_string_new clu_string_cstr
    clu_alloc clu_root_new clu_root_get clu_root_free clu_foreign_new clu_foreign_payload)
  # Mach-O prefixes C symbols with one underscore; ELF does not.
  if(NOT symbols MATCHES "[ \t]T[ \t]+_?${symbol}(\r?\n|$)")
    message(FATAL_ERROR "Missing unmangled C definition: ${symbol}")
  endif()
endforeach()

# Exported read-only data is R on ELF and S on Mach-O. ELF makes it D when it
# holds an address, as the definition of force does.
foreach(symbol
    CLU_RT_type_null CLU_RT_type_bool CLU_RT_type_int CLU_RT_type_real CLU_RT_type_char
    CLU_RT_type_string CLU_RT_type_file_name CLU_RT_type_date CLU_RT_type_stream CLU_RT_type_istream CLU_RT_type_any
    CLU_RT_definition_array CLU_RT_definition_sequence CLU_RT_definition_record
    CLU_RT_definition_struct CLU_RT_definition_oneof CLU_RT_definition_variant
    CLU_RT_definition_proctype CLU_RT_definition_itertype CLU_RT_definition_force)
  if(NOT symbols MATCHES "[ \t][DRS][ \t]+_?${symbol}(\r?\n|$)")
    message(FATAL_ERROR "Missing unmangled C data definition: ${symbol}")
  endif()
endforeach()
