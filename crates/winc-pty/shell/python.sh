# 在首次提示符前加载 Python 环境：用户为项目选择的环境（`_winc_python_env`），没有选择时为启动
# 目录中的 `.venv`、`venv`，都没有时为其中唯一一个其他名字的虚拟环境（有 `pyvenv.cfg` 的子目录；
# 有几个时不猜，免得与 winc 询问的不是同一个）。只读取文件属性，不执行项目中的激活脚本；conda
# 环境在用户配置了 `conda` 命令时交给 `conda activate`。由 bash、zsh 的集成脚本读取；本文件由 winc 生成。

_winc_activate_python() {
    # 已有活动的环境时只换上用户选择的环境，不加载自动找到的。
    if [[ -z ${_winc_python_env-} ]]; then
        [[ -z ${VIRTUAL_ENV-} && -z ${CONDA_PREFIX-} ]] || builtin return 0
    fi
    builtin local name root
    builtin local -a roots
    if [[ -n ${_winc_python_env-} ]]; then
        roots=("$_winc_python_env")
    else
        roots=("$_winc_python_root/.venv" "$_winc_python_root/venv")
        if [[ ! -f ${roots[0]}/pyvenv.cfg && ! -f ${roots[1]}/pyvenv.cfg ]]; then
            builtin local config globs
            builtin local -a others
            others=()
            # 匹配不到时 zsh 默认报错、bash 原样留下模式；两者都要让隐藏目录参与匹配。
            if [[ -n ${ZSH_VERSION-} ]]; then
                builtin setopt local_options null_glob glob_dots
            else
                globs=$(builtin shopt -p nullglob failglob dotglob)
                builtin shopt -s nullglob dotglob
                builtin shopt -u failglob
            fi
            for config in "$_winc_python_root"/*/pyvenv.cfg; do
                others+=("${config%/pyvenv.cfg}")
            done
            [[ -n ${ZSH_VERSION-} ]] || builtin eval "$globs"
            (( ${#others[@]} == 1 )) && roots=("${others[@]}")
        fi
    fi
    for root in "${roots[@]}"; do
        [[ -f $root/bin/python && -x $root/bin/python ]] || continue
        name=${root##*/}
        if [[ ! -f $root/pyvenv.cfg ]]; then
            [[ -d $root/conda-meta ]] || continue
            if builtin type conda >/dev/null 2>&1; then
                conda activate "$root"
                builtin break
            fi
            [[ ${root%/*} == */envs ]] || name=base
        fi
        _OLD_VIRTUAL_PATH=$PATH
        if [[ -n ${PYTHONHOME+x} ]]; then
            _OLD_VIRTUAL_PYTHONHOME=$PYTHONHOME
            builtin unset PYTHONHOME
        fi
        if [[ -f $root/pyvenv.cfg ]]; then
            _winc_python_kind=venv
            builtin export VIRTUAL_ENV="$root" VIRTUAL_ENV_PROMPT="($name) "
        else
            _winc_python_kind=conda
            builtin export CONDA_PREFIX="$root" CONDA_DEFAULT_ENV="$name"
        fi
        builtin export PATH="$root/bin:$PATH"
        if [[ -z ${VIRTUAL_ENV_DISABLE_PROMPT-} ]]; then
            _OLD_VIRTUAL_PS1=${PS1-}
            PS1="($name) ${PS1-}"
        fi
        deactivate() {
            builtin export PATH="$_OLD_VIRTUAL_PATH"
            builtin unset _OLD_VIRTUAL_PATH
            if [[ -n ${_OLD_VIRTUAL_PYTHONHOME+x} ]]; then
                builtin export PYTHONHOME="$_OLD_VIRTUAL_PYTHONHOME"
                builtin unset _OLD_VIRTUAL_PYTHONHOME
            fi
            if [[ -n ${_OLD_VIRTUAL_PS1+x} ]]; then
                PS1=$_OLD_VIRTUAL_PS1
                builtin unset _OLD_VIRTUAL_PS1
            fi
            if [[ $_winc_python_kind == conda ]]; then
                builtin unset CONDA_PREFIX CONDA_DEFAULT_ENV
            else
                builtin unset VIRTUAL_ENV VIRTUAL_ENV_PROMPT
            fi
            builtin unset _winc_python_kind
            builtin hash -r 2>/dev/null
            [[ ${1-} == nondestructive ]] || builtin unset -f deactivate
        }
        builtin hash -r 2>/dev/null
        builtin break
    done
}
_winc_activate_python
builtin unset -f _winc_activate_python
builtin unset _winc_python_root _winc_python_env
