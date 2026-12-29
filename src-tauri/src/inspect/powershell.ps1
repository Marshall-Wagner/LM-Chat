# Describes the command in $env:LM_CHAT_COMMAND as JSON, without running it.
# Wrapped in a block so that its own variables don't count as set.
& {
    $lang = 'System.Management.Automation.Language'
    $tokens = $errors = $null
    # Reading these would already look for the module. Without an answer, the user is asked.
    if ($env:LM_CHAT_COMMAND -match '(?s)\busing\b.*\b(module|assembly)\b|\bImport-DscResource\b') { return }
    $ast = [Management.Automation.Language.Parser]::ParseInput($env:LM_CHAT_COMMAND, [ref]$tokens, [ref]$errors)
    if ($errors) { return @{ error = "$($errors[0].Message) (line $($errors[0].Extent.StartLineNumber))" } | ConvertTo-Json -Compress }

    $nodes = @($ast.FindAll({ $true }, $true))
    # A chain is a && b, which only PowerShell 7 has.
    $plain = 'ScriptBlockAst', 'NamedBlockAst', 'PipelineAst', 'PipelineChainAst', 'CommandAst', 'CommandParameterAst', 'StringConstantExpressionAst',
        'ConstantExpressionAst', 'ArrayLiteralAst', 'MergingRedirectionAst'
    $own = @($nodes | Where-Object { $_ -is "$lang.FunctionDefinitionAst" } | ForEach-Object { $_.Name })

    # Values of an argument. "other" is only known when it runs, "more" continues a list.
    function Values($node) {
        if ($node -is "$lang.ArrayLiteralAst") {
            $first = $true
            foreach ($e in $node.Elements) {
                $value = Values $e
                if (-not $first -and $value.kind -eq 'text') { $value.kind = 'more' }
                $first = $false
                $value
            }
        }
        elseif ($node -is "$lang.ConstantExpressionAst") { @{ kind = 'text'; value = "$($node.Value)" } }
        else { @{ kind = 'other'; value = $node.Extent.Text } }
    }

    $missing = $false
    $commands = @(foreach ($c in $nodes) {
        if ($c -isnot "$lang.CommandAst") { continue }
        $name = $c.GetCommandName()
        $kind = 'unknown'; $target = ''; $source = ''
        if ($name -and $own -contains $name) { $kind = 'own' }
        # Looking up a network path would already contact that computer.
        elseif ($name -and $name -notmatch '^\s*[\\/]{2}|::') {
            $found = @(Get-Command -Name ([Management.Automation.WildcardPattern]::Escape($name)) -ErrorAction Ignore)[0]
            # ResolvedCommand is empty until the module has been loaded.
            for ($i = 0; $i -lt 5 -and $found.CommandType -eq 'Alias'; $i++) { $found = @(Get-Command -Name $found.Definition -ErrorAction Ignore)[0] }
            if ($found) { $kind = "$($found.CommandType)"; $target = $found.Name; $source = "$($found.Source)" }
            else { $kind = 'missing'; $missing = $true }
        }
        @{
            name = "$name"; kind = $kind; target = $target; source = $source
            pipeline = $c.Parent.Extent.StartOffset
            args = @(foreach ($e in ($c.CommandElements | Select-Object -Skip 1)) {
                if ($e -is "$lang.CommandParameterAst") {
                    @{ kind = 'name'; value = $e.ParameterName }
                    if ($e.Argument) { Values $e.Argument }
                } else { Values $e }
            })
        }
    })

    $set = @(foreach ($n in $nodes) {
        if ($n -is "$lang.AssignmentStatementAst") { $n.Left.FindAll({ $args[0] -is "$lang.VariableExpressionAst" }, $true) | ForEach-Object { $_.VariablePath.UserPath } }
        elseif ($n -is "$lang.ForEachStatementAst") { $n.Variable.VariablePath.UserPath }
        elseif ($n -is "$lang.ParameterAst") { $n.Name.VariablePath.UserPath }
    })
    $builtIn = '_', 'args', 'input', 'this', 'matches', 'switch', 'foreach', 'psitem', 'lastexitcode', 'psscriptroot', 'pscommandpath', 'stacktrace'
    $unset = @($nodes | Where-Object { $_ -is "$lang.VariableExpressionAst" } | ForEach-Object { $_.VariablePath.UserPath } | Select-Object -Unique | Where-Object {
        $v = $_ -replace '^(global|script|local|private):'
        $set -notcontains $_ -and $set -notcontains $v -and $builtIn -notcontains $v -and
            $(if ($v -match '^env:') { -not (Test-Path -LiteralPath $v) } elseif ($v -match ':') { $false } else { -not (Get-Variable -Name $v -Scope Global -ErrorAction Ignore) })
    })

    @{
        # Background is an & at the end, which goes on in another process.
        simple = -not $ast.ScriptRequirements -and -not @($nodes | Where-Object { $plain -notcontains $_.GetType().Name -or $_.Background })
        commands = $commands
        unset = $unset
        set = @($set | Select-Object -Unique)
        variables = @($nodes | Where-Object { $_ -is "$lang.VariableExpressionAst" } | ForEach-Object { "$($_.VariablePath.UserPath)" } | Select-Object -Unique)
        texts = @($nodes | Where-Object { $_ -is "$lang.StringConstantExpressionAst" -or $_ -is "$lang.ExpandableStringExpressionAst" } | ForEach-Object { "$($_.Value)" } | Select-Object -First 300)
        # Everything it could have meant.
        known = @(if ($missing) { Get-Command -CommandType Alias, Cmdlet, Function, Application | ForEach-Object { $_.Name } | Select-Object -Unique })
    } | ConvertTo-Json -Depth 6 -Compress
}
